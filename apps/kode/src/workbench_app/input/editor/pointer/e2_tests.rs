// @author kongweiguang
#![deny(unsafe_code)]

//! E2 acceptance tests: pixel hit-testing at DPI, fractional scroll, inertia, and capture hygiene.

mod support;

use std::fs;

use kode_core::services::ViewId;
use kode_editor::selection_gesture::PointerGestureModifiers;
use kpui::prelude::{CaptureRequest, Point, Px};

use super::session;
use super::state::PointerSelectionState;
use super::{
    EditorPointerTarget, handle_pointer_cancel_escape, handle_pointer_cancel_or_blur,
    handle_pointer_down_with_mods,
};
use support::{HitResult, ROW_H, run_session, simple_state};

fn e2_document() -> String {
    let mut lines = vec![
        "XXXXXXplain ascii line one".to_string(),
        "XXXXXX[CJK]中文测试码abc".to_string(),
        "XXXXXX[EMOJI]a😀b😀c".to_string(),
        "XXXXXX[TAB]a\tb\tc".to_string(),
        "XXXXXX[CJK]第二行中文数据".to_string(),
        "XXXXXX[EMOJI]d😀e😀f".to_string(),
        "XXXXXX[TAB]d\te\tf".to_string(),
        "XXXXXXfn block() {".to_string(),
    ];
    for i in 0..10 {
        lines.push(format!("XXXXXX    hidden_body_{i}();"));
    }
    lines.push("XXXXXX}".to_string());
    lines.push("XXXXXX[FOLD]tail_after_fold_中文".to_string());
    lines.push("XXXXXX[FOLD]second_fold_tail_abc".to_string());
    for i in 0..6 {
        lines.push(format!("XXXXXXplain_hscroll_line_{i}_abcdef"));
    }
    lines.join("\n") + "\n"
}

#[test]
fn hundred_random_character_boundaries_hit_across_100_125_150_dpi() {
    for (scale, seed) in [(1.0_f64, 11_u64), (1.25, 23), (1.5, 47)] {
        let results: Vec<HitResult> = run_session(scale, seed);
        assert_eq!(
            results.len(),
            100,
            "scale {scale} produced {} probes",
            results.len()
        );
        let mut counts = std::collections::BTreeMap::new();
        for result in &results {
            *counts.entry(result.category).or_insert(0_usize) += 1;
            assert_eq!(
                result.expected,
                result.actual,
                "scale {scale} category {} line {} scroll_col {} base {} x {} y {} hit wrong byte",
                result.category,
                result.line,
                result.scroll_col,
                result.scroll_base,
                result.x,
                result.y
            );
        }
        for category in ["cjk", "emoji", "tab", "fold", "hscroll"] {
            assert_eq!(
                counts.get(category).copied().unwrap_or(0),
                20,
                "scale {scale} {category}"
            );
        }
    }
}

#[test]
fn fractional_touchpad_scroll_accumulates_without_snap_back() {
    let (dir, state, controller) = simple_state("fraction", &"line\n".repeat(200));
    let mut sub = 0.0;
    let mut last_line = 0;
    for _ in 0..7 {
        let (_, next) = controller.borrow_mut().scroll_active_by_px(2.5, 30);
        sub = next;
        last_line = controller.borrow().active_view_state().scroll_line;
    }
    assert_eq!(
        last_line, 0,
        "fractional touchpad input must not snap to a row"
    );
    assert!(
        (sub - 17.5).abs() < 0.01,
        "expected 7*2.5px accumulated, got {sub}"
    );
    let (_, sub_after) = controller.borrow_mut().scroll_active_by_px(2.25, 30);
    assert!(
        (sub_after - 19.75).abs() < 0.01,
        "no truncation loss after continued input"
    );
    let _ = state;
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inertia_decays_by_elapsed_time_and_reverses_immediately() {
    use super::wheel_inertia::WheelInertiaState;
    let a = {
        let mut inertia = WheelInertiaState::new();
        inertia.add_impulse(120.0, 1000);
        let mut total = 0.0;
        for tick in 1..=4 {
            total += inertia.step(1000 + tick * 16);
        }
        total
    };
    let b = {
        let mut inertia = WheelInertiaState::new();
        inertia.add_impulse(120.0, 1000);
        inertia.step(1064)
    };
    assert!(
        (a - b).abs() < 0.001,
        "inertia must depend on elapsed time, not frame count ({a} vs {b})"
    );
    let mut reverse = WheelInertiaState::new();
    reverse.add_impulse(120.0, 1000);
    assert!(reverse.direction() > 0.0);
    reverse.add_impulse(-40.0, 1016);
    assert!(reverse.direction() < 0.0);
    assert!(
        reverse.step(1032) < 0.0,
        "opposite input must cancel old momentum immediately"
    );
}

#[test]
fn drag_capture_cleanup_on_blur_capture_lost_tab_switch_and_escape() {
    let (dir, mut state, controller) = simple_state("capture", "hello world\nsecond line\n");
    let mut pointer = PointerSelectionState::new();
    let target = EditorPointerTarget::CodeLine {
        line_number: 1,
        byte_in_line: Some(2),
        rel_x_px: None,
        seg_idx: 0,
    };
    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut pointer,
        100,
        Point::new(Px(100.0), Px(ROW_H * 0.5)),
        PointerGestureModifiers::default(),
        target,
    );
    assert!(pointer.has_active_capture());
    let cap = handle_pointer_cancel_or_blur(&mut state, &mut pointer);
    assert_eq!(cap, CaptureRequest::Release);
    assert!(!pointer.has_active_capture());
    assert!(!state.shell.w6.editor_dragging);

    state.controller.borrow_mut().select_byte_range(0, 5);
    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut pointer,
        200,
        Point::new(Px(100.0), Px(ROW_H * 0.5)),
        PointerGestureModifiers::default(),
        target,
    );
    let (cancelled, cap) = handle_pointer_cancel_escape(&mut state, &mut pointer);
    assert!(cancelled);
    assert_eq!(cap, CaptureRequest::Release);
    assert_eq!(
        state
            .controller
            .borrow()
            .active_view_state()
            .selection_range(),
        Some((0, 5))
    );
    assert!(!pointer.has_active_capture());

    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut pointer,
        300,
        Point::new(Px(100.0), Px(ROW_H * 0.5)),
        PointerGestureModifiers::default(),
        target,
    );
    let views = controller.borrow().registry_view_ids();
    let active = controller.borrow().active_view_id();
    let other = views
        .iter()
        .copied()
        .find(|v| Some(*v) != active)
        .unwrap_or(views[0]);
    let _ = controller
        .borrow_mut()
        .activate_view(ViewId::new(other.raw()));
    let cap = session::cancel_capture_if_view_changed(&mut state, &mut pointer);
    assert_eq!(cap, CaptureRequest::Release);
    assert!(!pointer.has_active_capture());
    assert!(!state.shell.w6.editor_dragging);
    let _ = fs::remove_dir_all(&dir);
}
