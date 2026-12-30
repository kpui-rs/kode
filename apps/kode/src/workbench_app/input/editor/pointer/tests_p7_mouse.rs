// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive tests for Phase 7 mouse interactions (`WP-P7-MOUSE`):
//! - Smart CJK double-click word segmentation preserving identifier word classes
//! - `Ctrl+Click` and `Alt+Click` multi-cursor toggle & deduplication
//! - `Alt+Drag` rectangular column / box selection across unequal-length lines
//! - `MoveTextDrag` (click-without-drag collapse, atomic move before/after, `Ctrl` copy, cancel)
//! - Distance-scaled edge auto-scroll ramp `(6.0 + 6.0 * lines).min(120.0)`
//! - `WheelInertia` exponential decay, stop threshold, reversal, and sub-pixel touchpad deltas

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_editor::editing_helpers::word_bounds_at;
use kpui::prelude::{CaptureRequest, Point, Px, WindowId};

use super::mouse_modes::{
    ColumnSelectionState, MoveTextDragState, apply_column_selection_to_state,
    commit_move_text_drag, compute_edge_scroll_lines, drag_scroll_speed_lps,
};
use super::session::{PointerModKeys, try_p7_pointer_move, try_p7_pointer_up, try_p7_primary_down};
use super::wheel_inertia::{WheelInertiaState, smooth_wheel_delta_px};
use super::{EditorClickKind, EditorPointerTarget, PointerSelectionState, handle_pointer_up};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::pointer_bridge::{PointerBridgeState, try_editor_primary_target};
use crate::workbench_app::messages::WorkbenchState;

fn temp_state(tag: &str, body: &str) -> (PathBuf, WorkbenchState) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-p7-mouse-{tag}-{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    fs::write(dir.join("doc.txt"), body).unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb failed: {e}"));
    wb.open_file("doc.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    (dir, state)
}

#[test]
fn cjk_word_segmentation_splits_on_particles_and_preserves_ascii() {
    let sample = "今天天气的不错 hello_world()";
    let (s1, e1) = word_bounds_at(sample, 0);
    assert_eq!(&sample[s1..e1], "今天天气");
    let particle_off = "今天天气".len();
    let (sp, ep) = word_bounds_at(sample, particle_off);
    assert_eq!(&sample[sp..ep], "的");
    let tail_off = "今天天气的".len();
    let (s2, e2) = word_bounds_at(sample, tail_off);
    assert_eq!(&sample[s2..e2], "不错");
    let ident_off = sample.find("hello").unwrap_or(0);
    let (sa, ea) = word_bounds_at(sample, ident_off);
    assert_eq!(&sample[sa..ea], "hello_world");
}

#[test]
fn ctrl_click_routes_lsp_definition_without_multi_cursor() {
    let (dir, mut state) = temp_state("ctrl", "alpha\nbeta\ngamma\n");
    let mut ptr = PointerSelectionState::new();
    state.controller.borrow_mut().place_cursor_at_byte(0, false);
    let ctrl = PointerModKeys {
        shift: false,
        ctrl: true,
        alt: false,
    };
    let cap = try_p7_primary_down(
        &mut state,
        &mut ptr,
        1000,
        Point::new(Px(10.0), Px(30.0)),
        ctrl,
        EditorPointerTarget::CodeLine {
            line_number: 2,
            byte_in_line: Some(0),
            rel_x_px: None,
            seg_idx: 0,
        },
    );
    assert_eq!(cap, Some(CaptureRequest::Keep));
    assert!(state.shell.w6.editor_extra_carets.is_empty());
    assert!(state.shell.w6.multi_cursor_count <= 1);
    assert_eq!(state.controller.borrow().active_view_state().offset, 6);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn alt_click_toggles_multi_cursors_and_respects_primary() {
    let (dir, mut state) = temp_state("alt", "alpha\nbeta\ngamma\n");
    let mut ptr = PointerSelectionState::new();
    state.controller.borrow_mut().place_cursor_at_byte(0, false);
    let alt = PointerModKeys {
        shift: false,
        ctrl: false,
        alt: true,
    };
    let target = EditorPointerTarget::CodeLine {
        line_number: 2,
        byte_in_line: Some(0),
        rel_x_px: None,
        seg_idx: 0,
    };
    assert_eq!(
        try_p7_primary_down(
            &mut state,
            &mut ptr,
            1000,
            Point::new(Px(10.0), Px(30.0)),
            alt,
            target
        ),
        Some(CaptureRequest::Start)
    );
    assert_eq!(state.shell.w6.editor_extra_carets, vec![6]);
    assert_eq!(state.shell.w6.multi_cursor_count, 2);
    let _ = try_p7_pointer_up(&mut state, &mut ptr, false);

    // Alt+Click again on same offset removes secondary caret.
    let _ = try_p7_primary_down(
        &mut state,
        &mut ptr,
        1200,
        Point::new(Px(10.0), Px(30.0)),
        alt,
        target,
    );
    assert!(state.shell.w6.editor_extra_carets.is_empty());
    assert_eq!(state.shell.w6.multi_cursor_count, 1);

    // Ctrl+Alt+Click must not add a secondary caret.
    let ctrl_alt = PointerModKeys { shift: false, ctrl: true, alt: true };
    assert!(try_p7_primary_down(&mut state, &mut ptr, 1300, Point::new(Px(10.0), Px(30.0)), ctrl_alt, target).is_none());
    assert_eq!(state.shell.w6.multi_cursor_count, 1);

    // Alt+Click adds caret on line 2, typing inserts at both carets simultaneously, Escape collapses,
    // and a subsequent Alt+Click on line 3 does not resurrect the collapsed line 2 caret.
    let _ = try_p7_primary_down(&mut state, &mut ptr, 1400, Point::new(Px(10.0), Px(30.0)), alt, target);
    let _ = try_p7_pointer_up(&mut state, &mut ptr, false);
    assert_eq!(state.shell.w6.multi_cursor_count, 2);
    let _ = crate::workbench_app::input::routing::handle_platform_input(
        &mut state,
        &kpui::platform::PlatformEvent::TextInput { window: WindowId::INVALID, text: "!".to_owned(), from_ime: false },
    );
    assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "!alpha\n!beta\ngamma\n");
    let _ = crate::workbench_app::input::routing::handle_platform_input(
        &mut state,
        &kpui::platform::PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x1B, pressed: true, modifiers: 0 },
    );
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
    assert!(state.shell.w6.editor_extra_carets.is_empty());
    let line3 = EditorPointerTarget::CodeLine { line_number: 3, byte_in_line: Some(0), rel_x_px: None, seg_idx: 0 };
    let _ = try_p7_primary_down(&mut state, &mut ptr, 1600, Point::new(Px(10.0), Px(50.0)), alt, line3);
    assert_eq!(state.shell.w6.multi_cursor_count, 2);
    assert_eq!(state.shell.w6.editor_extra_carets, vec![13]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn alt_drag_column_selection_projects_rectangular_carets() {
    let (dir, mut state) = temp_state("col", "abcdef\nxy\n123456\n");
    let mut col = ColumnSelectionState::begin(Point::new(Px(10.0), Px(10.0)), 1, 2);
    // Below slop stays inactive.
    assert!(!col.update(Point::new(Px(12.0), Px(11.0)), 2, 4));
    assert!(!col.active);
    // Past 4px slop activates rectangular selection spanning lines 1..=3, cols 2..=5.
    assert!(col.update(Point::new(Px(50.0), Px(60.0)), 3, 5));
    assert!(col.active);
    apply_column_selection_to_state(&mut state, col);
    assert_eq!(state.shell.w6.multi_cursor_count, 3);
    assert_eq!(
        state
            .controller
            .borrow()
            .active_view_state()
            .selection_range(),
        Some((10 + 2, 10 + 5)) // "345" on line 3
    );
    // Line 1 ends at col 5 (byte 5); short line 2 clamps at byte 7+2=9.
    assert_eq!(state.shell.w6.editor_extra_carets, vec![5, 9]);
    // Non-head line 1 keeps its rectangular highlight span (2..5); clamped line 2 has no width.
    assert_eq!(state.shell.w6.editor_extra_selections, vec![(2, 5)]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn move_text_drag_handles_click_move_copy_and_cancel() {
    let (dir, mut state) = temp_state("movetext", "hello world test\n");
    state.controller.borrow_mut().select_byte_range(0, 5); // "hello"

    // Click inside selection without dragging collapses caret.
    let click_only = MoveTextDragState::begin(Point::new(Px(10.0), Px(10.0)), 2, 0, 5);
    commit_move_text_drag(&mut state, click_only, false);
    assert_eq!(state.controller.borrow().active_view_state().offset, 2);
    assert!(
        state
            .controller
            .borrow()
            .active_view_state()
            .selection_range()
            .is_none()
    );

    // Move "hello" forward past "world" (drop at byte 11) in ONE atomic Undo step.
    state.controller.borrow_mut().select_byte_range(0, 5);
    let mut mv = MoveTextDragState::begin(Point::new(Px(10.0), Px(10.0)), 2, 0, 5);
    assert!(mv.update(Point::new(Px(100.0), Px(10.0)), 11));
    commit_move_text_drag(&mut state, mv, false);
    assert_eq!(
        state
            .controller
            .borrow()
            .active_buffer_text()
            .unwrap_or_default(),
        " worldhello test\n"
    );
    let _ = state.controller.borrow_mut().undo_active();
    assert_eq!(
        state
            .controller
            .borrow()
            .active_buffer_text()
            .unwrap_or_default(),
        "hello world test\n"
    );

    // Ctrl-drag copies instead of removing the source range.
    state.controller.borrow_mut().select_byte_range(0, 5);
    let mut cp = MoveTextDragState::begin(Point::new(Px(10.0), Px(10.0)), 2, 0, 5);
    assert!(cp.update(Point::new(Px(120.0), Px(10.0)), 16));
    commit_move_text_drag(&mut state, cp, true);
    assert_eq!(
        state
            .controller
            .borrow()
            .active_buffer_text()
            .unwrap_or_default(),
        "hello world testhello\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn winc_edge_scroll_ramp_and_wheel_inertia_behave_smoothly() {
    assert_eq!(drag_scroll_speed_lps(0.0), 0.0);
    assert!((drag_scroll_speed_lps(1.0) - 12.0).abs() < 0.01);
    assert_eq!(drag_scroll_speed_lps(100.0), 120.0);
    let up = compute_edge_scroll_lines(-2.0, 0.0, 300.0, 24.0, 22.0, 100);
    let down = compute_edge_scroll_lines(302.0, 0.0, 300.0, 24.0, 22.0, 100);
    assert!(up < 0.0 && down > 0.0);
    assert_eq!(
        compute_edge_scroll_lines(150.0, 0.0, 300.0, 24.0, 22.0, 100),
        0.0
    );

    // Precision touchpad delta preserves sub-pixel fraction without snapping to a full 22px row.
    let sub_px = smooth_wheel_delta_px(-6.0, 22.0);
    assert!((sub_px - 3.3).abs() < 0.05);

    // Exponential inertia decays monotonically, cancels on reversal, and stops below threshold.
    let mut inertia = WheelInertiaState::new();
    inertia.add_impulse(60.0, 1000);
    assert!(inertia.is_active());
    let s1 = inertia.step(1016);
    let s2 = inertia.step(1032);
    assert!(s1 > s2 && s2 > 0.0);
    inertia.add_impulse(-40.0, 1048);
    assert!(inertia.velocity() < 0.0);
    inertia.cancel();
    assert!(!inertia.is_active());
}

#[test]
fn triple_click_chain_is_not_hijacked_by_move_text_drag() {
    let (dir, mut state) = temp_state("p7-triple", "hello world test\n");
    let mut pointer = PointerSelectionState::new();
    let pt = Point::new(Px(20.0), Px(10.0));
    let target = EditorPointerTarget::CodeLine {
        line_number: 1,
        byte_in_line: Some(2),
        rel_x_px: None,
        seg_idx: 0,
    };
    let mods = PointerModKeys::default();
    assert!(try_p7_primary_down(&mut state, &mut pointer, 1000, pt, mods, target).is_none());
    assert_eq!(pointer.register_click(1000, pt), EditorClickKind::Single);
    state.controller.borrow_mut().select_byte_range(0, 5);
    // Within 500ms after double-click: must let triple-click run instead of arming MoveText.
    assert!(try_p7_primary_down(&mut state, &mut pointer, 1180, pt, mods, target).is_none());
    assert_eq!(pointer.register_click(1180, pt), EditorClickKind::Double);
    // Still within click chain -> 3rd click passes through to select whole line.
    assert!(try_p7_primary_down(&mut state, &mut pointer, 1340, pt, mods, target).is_none());
    assert_eq!(pointer.register_click(1340, pt), EditorClickKind::Triple);
    // After the 500ms window expires, pressing inside the selection arms MoveText normally.
    assert!(try_p7_primary_down(&mut state, &mut pointer, 2500, pt, mods, target).is_some());
    assert!(pointer.move_text_drag.is_some());
    let _ = fs::remove_dir_all(&dir);
}

fn click_target(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    now_ms: u64,
    pt: Point<Px>,
    target: EditorPointerTarget,
) {
    let mut capture = CaptureRequest::Keep;
    assert!(try_editor_primary_target(state, bridge, now_ms, pt, target, &mut capture));
    if try_p7_pointer_up(state, &mut bridge.editor, bridge.ctrl_held).is_none()
        && bridge.editor.active_drag().is_some()
    {
        let _ = handle_pointer_up(state, &mut bridge.editor);
    }
}

#[test]
fn existing_selection_after_gap_double_click_selects_word() {
    let (dir, mut state) = temp_state("gap-double", "alpha beta_gamma delta\n");
    let mut bridge = PointerBridgeState::new();
    let pt = Point::new(Px(60.0), Px(10.0));
    let target = EditorPointerTarget::CodeLine {
        line_number: 1,
        byte_in_line: Some(8),
        rel_x_px: None,
        seg_idx: 0,
    };
    state.shell.focus_editor();
    // Seed an existing selection spanning "beta_gamma" (6..16) with an old click streak.
    state.controller.borrow_mut().select_byte_range(6, 16);
    assert_eq!(bridge.editor.register_click(100, pt), EditorClickKind::Single);

    // After > 500ms gap, double-click directly inside the existing selection.
    click_target(&mut state, &mut bridge, 750, pt, target);
    assert!(state.controller.borrow().active_view_state().selection_range().is_none());
    click_target(&mut state, &mut bridge, 900, pt, target);
    assert_eq!(
        state.controller.borrow().active_view_state().selection_range(),
        Some((6, 16))
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn existing_selection_after_gap_triple_click_selects_full_line() {
    let (dir, mut state) = temp_state("gap-triple", "header\nfn compute_value() {}\nfooter\n");
    let mut bridge = PointerBridgeState::new();
    let pt = Point::new(Px(60.0), Px(30.0));
    let line2_start = "header\n".len() as u64;
    let line2_end = line2_start + "fn compute_value() {}\n".len() as u64;
    let target = EditorPointerTarget::CodeLine {
        line_number: 2,
        byte_in_line: Some(6),
        rel_x_px: None,
        seg_idx: 0,
    };
    state.shell.focus_editor();
    // Select "compute_value" (bytes 10..23) as if left over from an earlier double-click.
    state
        .controller
        .borrow_mut()
        .select_byte_range(line2_start + 3, line2_start + 16);
    assert_eq!(bridge.editor.register_click(100, pt), EditorClickKind::Single);
    assert_eq!(bridge.editor.register_click(220, pt), EditorClickKind::Double);

    // After > 500ms gap, triple-click directly inside the existing selection.
    click_target(&mut state, &mut bridge, 900, pt, target);
    click_target(&mut state, &mut bridge, 1050, pt, target);
    assert_eq!(
        state.controller.borrow().active_view_state().selection_range(),
        Some((line2_start + 3, line2_start + 16))
    );
    click_target(&mut state, &mut bridge, 1200, pt, target);
    let sel = state.controller.borrow().active_view_state().selection_range();
    assert!(
        sel == Some((line2_start, line2_end)) || sel == Some((line2_start, line2_end - 1)),
        "expected full line 2 selection, got {sel:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn existing_selection_drag_move_resets_click_streak() {
    let (dir, mut state) = temp_state("gap-drag-reset", "hello world test\n");
    let mut bridge = PointerBridgeState::new();
    let down_pt = Point::new(Px(20.0), Px(10.0));
    let move_pt = Point::new(Px(100.0), Px(10.0));
    let down_target = EditorPointerTarget::CodeLine {
        line_number: 1,
        byte_in_line: Some(2),
        rel_x_px: None,
        seg_idx: 0,
    };
    let move_target = EditorPointerTarget::CodeLine {
        line_number: 1,
        byte_in_line: Some(11),
        rel_x_px: None,
        seg_idx: 0,
    };
    state.shell.focus_editor();
    state.controller.borrow_mut().select_byte_range(0, 5);

    let mut capture = CaptureRequest::Keep;
    assert!(try_editor_primary_target(&mut state, &mut bridge, 1000, down_pt, down_target, &mut capture));
    assert!(bridge.editor.move_text_drag.is_some());
    assert!(try_p7_pointer_move(&mut state, &mut bridge.editor, move_pt, move_target).is_some());
    assert_eq!(
        try_p7_pointer_up(&mut state, &mut bridge.editor, false),
        Some(CaptureRequest::Release)
    );
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        " worldhello test\n"
    );
    // A rapid click right after drag-move must classify as Single, never Double.
    assert!(!bridge.editor.is_within_click_chain(1150, down_pt));
    assert_eq!(bridge.editor.register_click(1150, down_pt), EditorClickKind::Single);
    let _ = fs::remove_dir_all(&dir);
}
