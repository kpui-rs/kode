// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive unit & headless integration tests for `WP-ED-1ab-WIRE`:
//! - `RowXLayout` CJK double-width, 4-column Tab, and soft-wrap half-cell affinity click-to-caret
//! - Two-stage `disjoint + pending` drag preview & lossless `Escape` cancel
//! - `Alt+Click` multi-cursor toggling, shell sync, and multi-caret highlight rendering
//! - Sticky `f64` vertical pixel goal (`Up`/`Down`/`Shift+Up`/`Shift+Down`) across empty/CJK lines
//! - `f64` `ScrollAnchor` / `ScrollbarThumb` drag (grab-offset preserved) & track paging on 100k lines
//! - Tab width lock (`locked_tab_width_px`) clamping on rapid close

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_editor::scroll_anchor::{ScrollbarDragState, TrackClickOutcome, drag_pointer_to_scroll, track_click_to_scroll};
use kode_editor::selection_gesture::PointerGestureModifiers;
use kpui::prelude::{CaptureRequest, HeadlessHost, Point, Px, Size, WindowId};

use super::scrollbar::compute_editor_scrollbar_thumb;
use super::{
    EditorPointerTarget, PointerSelectionState, handle_pointer_cancel_escape,
    handle_pointer_down_with_mods, handle_pointer_move, handle_pointer_up,
};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::SettingsState;

fn make_temp_doc(tag: &str, body: &str) -> (PathBuf, WorkbenchState) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-ed1ab-{tag}-{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    fs::write(dir.join("sample.txt"), body).unwrap_or_else(|e| panic!("write failed: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .controller
        .borrow_mut()
        .open_file("sample.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let state = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);
    (dir, state)
}

#[test]
fn row_x_cjk_tab_and_half_cell_affinity_hit_test() {
    let (dir, mut state) = make_temp_doc("rowx", "\tab中文cd\n");
    let mut ptr = PointerSelectionState::new();
    let cell = f64::from(crate::workbench_app::font_metrics::mono_cell_width_px(
        crate::workbench_app::chrome::tokens::CODE_FONT,
    ));
    // Tab = 4 cells, 'a' = 1 cell, 'b' = 1 cell, CJK glyph = 2 cells (left/right half affinity).
    let cjk_left = cell * 6.2;
    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut ptr,
        100,
        Point::new(Px(400.0), Px(100.0)),
        PointerGestureModifiers::default(),
        EditorPointerTarget::CodeLine {
            line_number: 1,
            byte_in_line: None,
            rel_x_px: Some(cjk_left),
            seg_idx: 0,
        },
    );
    let _ = handle_pointer_up(&mut state, &mut ptr);
    assert_eq!(state.controller.borrow().active_view_state().offset, 3); // "\tab"

    let cjk_right = cell * 7.7;
    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut ptr,
        800,
        Point::new(Px(400.0), Px(100.0)),
        PointerGestureModifiers::default(),
        EditorPointerTarget::CodeLine {
            line_number: 1,
            byte_in_line: None,
            rel_x_px: Some(cjk_right),
            seg_idx: 0,
        },
    );
    let _ = handle_pointer_up(&mut state, &mut ptr);
    assert_eq!(state.controller.borrow().active_view_state().offset, 6); // after CJK glyph
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pending_drag_cancel_on_escape_restores_prior_selection() {
    let (dir, mut state) = make_temp_doc("esc", "hello world\nsecond line\n");
    let mut ptr = PointerSelectionState::new();
    state.controller.borrow_mut().select_byte_range(0, 5);
    assert_eq!(
        state.controller.borrow().active_view_state().selection_range(),
        Some((0, 5))
    );

    // Start dragging from byte 6..11, then cancel with Escape before mouse-up.
    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut ptr,
        1000,
        Point::new(Px(400.0), Px(100.0)),
        PointerGestureModifiers::default(),
        EditorPointerTarget::CodeLine {
            line_number: 1,
            byte_in_line: Some(6),
            rel_x_px: None,
            seg_idx: 0,
        },
    );
    let _ = handle_pointer_move(
        &mut state,
        &mut ptr,
        1050,
        Point::new(Px(450.0), Px(100.0)),
        EditorPointerTarget::CodeLine {
            line_number: 1,
            byte_in_line: Some(11),
            rel_x_px: None,
            seg_idx: 0,
        },
        None,
    );
    let (cancelled, cap) = handle_pointer_cancel_escape(&mut state, &mut ptr);
    assert!(cancelled);
    assert_eq!(cap, CaptureRequest::Release);
    assert_eq!(
        state.controller.borrow().active_view_state().selection_range(),
        Some((0, 5))
    );
    assert_eq!(state.controller.borrow().active_view_state().offset, 5);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn alt_click_multi_cursor_toggles_and_clears_cleanly() {
    let (dir, mut state) = make_temp_doc("alt", "alpha\nbeta\ngamma\n");
    let mut ptr = PointerSelectionState::new();
    // Place primary caret at byte 0.
    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut ptr,
        100,
        Point::new(Px(400.0), Px(100.0)),
        PointerGestureModifiers::default(),
        EditorPointerTarget::CodeLine {
            line_number: 1,
            byte_in_line: Some(0),
            rel_x_px: None,
            seg_idx: 0,
        },
    );
    let _ = handle_pointer_up(&mut state, &mut ptr);

    // Alt+Click line 2 start (byte 6) and line 3 start (byte 11).
    let alt = PointerGestureModifiers {
        shift: false,
        alt: true,
    };
    for line in [2_u64, 3] {
        let _ = handle_pointer_down_with_mods(
            &mut state,
            &mut ptr,
            1000 * line,
            Point::new(Px(400.0), Px(100.0 + line as f32 * 22.0)),
            alt,
            EditorPointerTarget::CodeLine {
                line_number: line,
                byte_in_line: Some(0),
                rel_x_px: None,
                seg_idx: 0,
            },
        );
    }
    assert_eq!(state.shell.w6.editor_extra_carets, vec![6, 11]);
    assert_eq!(state.shell.w6.multi_cursor_count, 3);

    // Alt+Click byte 6 again toggles it off.
    let _ = handle_pointer_down_with_mods(
        &mut state,
        &mut ptr,
        5000,
        Point::new(Px(400.0), Px(144.0)),
        alt,
        EditorPointerTarget::CodeLine {
            line_number: 2,
            byte_in_line: Some(0),
            rel_x_px: None,
            seg_idx: 0,
        },
    );
    assert_eq!(state.shell.w6.editor_extra_carets, vec![11]);
    assert_eq!(state.shell.w6.multi_cursor_count, 2);

    // Escape clears secondary carets when no drag is pending.
    let (cancelled, _) = handle_pointer_cancel_escape(&mut state, &mut ptr);
    assert!(cancelled);
    assert!(state.shell.w6.editor_extra_carets.is_empty());
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sticky_vertical_goal_preserves_pixel_x_across_empty_and_cjk_lines() {
    let (dir, state) = make_temp_doc("goal", "abcdefghij\n\n中文测试行长文本\n");
    let mut ptr = PointerSelectionState::new();
    // Place cursor at byte 6 ('g') on line 1.
    state.controller.borrow_mut().place_cursor_at_byte(6, false);
    let metrics = state.controller.borrow().editor_row_metrics(None);
    // Move down to empty line 2, then down to CJK line 3 — goal X remains column 6 (~3 CJK chars).
    state.controller.borrow_mut().move_or_extend_vertical_with_goal(
        1,
        false,
        metrics,
        &mut ptr.preferred_x_px,
    );
    assert_eq!(state.controller.borrow().cursor_line_1based(), 2);
    state.controller.borrow_mut().move_or_extend_vertical_with_goal(
        1,
        true,
        metrics,
        &mut ptr.preferred_x_px,
    );
    let vs = state.controller.borrow().active_view_state();
    assert_eq!(state.controller.borrow().cursor_line_1based(), 3);
    assert!(vs.selection_range().is_some());
    // Line 3 starts at byte 12; 3 CJK glyphs = 9 bytes (byte 21).
    assert_eq!(vs.offset, 12 + 9);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scroll_anchor_and_scrollbar_virtualize_100k_lines_in_f64() {
    let mut body = String::with_capacity(100_000 * 10);
    for i in 0..100_000 {
        body.push_str(&format!("line {i:06}\n"));
    }
    let (dir, state) = make_temp_doc("100k", &body);
    let visible = 30_u64;
    let total = state.controller.borrow().active_line_count();
    assert!(total >= 100_000);

    // Jump halfway down in f64 pixels and verify strictly O(viewport) row window.
    let row_h = f64::from(crate::theme::metrics::code_line_height_px(
        crate::workbench_app::chrome::tokens::CODE_FONT,
    ));
    let mid_px = 50_000.0 * row_h + 7.5;
    let (changed, sub_px) = state
        .controller
        .borrow_mut()
        .scroll_active_to_top_px(mid_px, visible);
    assert!(changed);
    assert!((sub_px - 7.5).abs() < 0.01);
    let win = state
        .controller
        .borrow()
        .active_viewport_window_f64(sub_px, visible);
    assert_eq!(win.first_row, 50_000);
    assert!(win.visible_row_count <= (visible + 2) as usize);

    // Verify f64 scrollbar thumb math enforces 24px min thumb and preserves grab point on drag.
    let thumb = compute_editor_scrollbar_thumb(50_000, sub_px, visible, total, 660.0)
        .unwrap_or_else(|| panic!("expected scrollbar thumb for 100k lines"));
    assert!(thumb.thumb_len_px >= 24.0);
    let cur_scroll = 50_000.0 * row_h + sub_px;
    let drag = ScrollbarDragState::begin(thumb.thumb_offset_px + 6.0, thumb, cur_scroll);
    let dragged_scroll = drag_pointer_to_scroll(thumb.thumb_offset_px + 6.0, thumb, drag);
    assert!((dragged_scroll - cur_scroll).abs() < 1.0);
    assert!(matches!(
        track_click_to_scroll(0.0, cur_scroll, 660.0, thumb),
        TrackClickOutcome::PageBack(_)
    ));
    assert!(matches!(
        track_click_to_scroll(659.0, cur_scroll, 660.0, thumb),
        TrackClickOutcome::PageForward(_)
    ));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tab_width_lock_persists_during_close_and_unlocks_on_exit() {
    let mut scroll = crate::workbench_app::tabs_state::TabBarScrollState::default();
    scroll.lock_width_on_close(142.0);
    assert_eq!(scroll.locked_tab_width_px, Some(142.0));
    scroll.lock_width_on_close(999.0);
    assert_eq!(
        scroll.locked_tab_width_px,
        Some(crate::workbench_app::tabs_state::TAB_MAX_WIDTH_PX)
    );
    scroll.unlock_width_on_exit();
    assert_eq!(scroll.locked_tab_width_px, None);
}

#[test]
fn intercept_editor_key_uses_canonical_shift_and_ctrl_bitmasks() {
    const VK_UP: u32 = 0x26;
    const VK_DOWN: u32 = 0x28;
    const MOD_SHIFT: u16 = 0x01;
    const MOD_CONTROL: u16 = 0x02;

    let (dir, mut state) = make_temp_doc("mod-bits", "abcdefghij\n\n中文测试行长文本\n");
    let mut ptr = PointerSelectionState::new();
    // Place caret at byte 6 ('g') on line 1.
    state.controller.borrow_mut().place_cursor_at_byte(6, false);

    // Ctrl+Up / Ctrl+Down (0x02) must NOT be hijacked as Shift selection extension.
    assert_eq!(
        super::session::intercept_editor_key(
            &mut state,
            &mut ptr,
            VK_DOWN,
            MOD_CONTROL,
            PointerGestureModifiers::default(),
        ),
        None
    );
    assert_eq!(
        super::session::intercept_editor_key(
            &mut state,
            &mut ptr,
            VK_UP,
            MOD_CONTROL,
            PointerGestureModifiers::default(),
        ),
        None
    );
    let after_ctrl = state.controller.borrow().active_view_state();
    assert_eq!(after_ctrl.offset, 6);
    assert_eq!(after_ctrl.selection_range(), None);
    assert_eq!(ptr.preferred_x_px, None);

    // Shift+Down (0x01) extends selection via sticky preferred_x_px even when mods.shift is false.
    let res1 = super::session::intercept_editor_key(
        &mut state,
        &mut ptr,
        VK_DOWN,
        MOD_SHIFT,
        PointerGestureModifiers::default(),
    );
    assert_eq!(res1, Some((true, CaptureRequest::Keep)));
    let goal_x = ptr.preferred_x_px;
    assert!(goal_x.is_some());
    assert_eq!(state.controller.borrow().cursor_line_1based(), 2);

    let res2 = super::session::intercept_editor_key(
        &mut state,
        &mut ptr,
        VK_DOWN,
        MOD_SHIFT,
        PointerGestureModifiers::default(),
    );
    assert_eq!(res2, Some((true, CaptureRequest::Keep)));
    assert_eq!(ptr.preferred_x_px, goal_x);
    let vs = state.controller.borrow().active_view_state();
    assert_eq!(state.controller.borrow().cursor_line_1based(), 3);
    assert_eq!(vs.selection_range(), Some((6, 12 + 9)));
    assert_eq!(state.shell.w6.editor_preferred_x_px, goal_x);

    // Shift+Up (0x01) steps back onto empty line 2 preserving sticky preferred_x_px.
    let res3 = super::session::intercept_editor_key(
        &mut state,
        &mut ptr,
        VK_UP,
        MOD_SHIFT,
        PointerGestureModifiers::default(),
    );
    assert_eq!(res3, Some((true, CaptureRequest::Keep)));
    assert_eq!(ptr.preferred_x_px, goal_x);
    assert_eq!(state.controller.borrow().cursor_line_1based(), 2);
    assert!(state.controller.borrow().active_view_state().selection_range().is_some());

    let _ = fs::remove_dir_all(&dir);
}
