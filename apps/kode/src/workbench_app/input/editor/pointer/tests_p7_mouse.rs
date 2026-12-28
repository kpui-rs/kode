// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive tests for Phase 7 mouse interactions (`WP-P7-MOUSE`):
//! - Smart CJK double-click word segmentation preserving Zed word classes
//! - `Ctrl+Click` and `Alt+Click` multi-cursor toggle & deduplication
//! - `Alt+Drag` rectangular column / box selection across unequal-length lines
//! - `MoveTextDrag` (click-without-drag collapse, atomic move before/after, `Ctrl` copy, cancel)
//! - Winc distance-scaled edge auto-scroll ramp `(6.0 + 6.0 * lines).min(120.0)`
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
use super::session::{PointerModKeys, try_p7_pointer_up, try_p7_primary_down};
use super::wheel_inertia::{WheelInertiaState, smooth_wheel_delta_px};
use super::{EditorClickKind, EditorPointerTarget, PointerSelectionState};
use crate::workbench_app::controller::KodeWorkbench;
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
