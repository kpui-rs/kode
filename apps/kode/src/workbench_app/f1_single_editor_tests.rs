// @author kongweiguang
#![deny(unsafe_code)]

//! F1 product-level single-editor suite exercising all eight required user flows
//! through the live `AppRuntime<WorkbenchApp, _>` and real `PlatformEvent` pipeline.

#[path = "f1_single_editor_harness.rs"]
pub(crate) mod harness;
#[path = "f1_single_editor_pointer.rs"]
mod pointer;

use kpui::platform::PlatformEvent;
use kpui::prelude::{NodeKey, WindowId};

use self::harness::{
    MOD_CONTROL, MOD_SHIFT, TempProject, VK_BACK, VK_S, buffer_text, editor_slots_for,
    editor_texts_for, key_down, open_live_runtime, pump_events, wait_for_folds,
};
use self::pointer::{PointerScenario, run_pointer_scenario};
use crate::workbench_app::emit::editor::split::SPLIT_DIVIDER_KEY;
use crate::workbench_app::messages::WorkbenchMsg;

const VK_END: u32 = 0x23;
const VK_ESCAPE: u32 = 0x1B;
const VK_J: u32 = 0x4A;
const VK_L: u32 = 0x4C;
const VK_Z: u32 = 0x5A;
const MOD_ALT: u16 = 4;

/// Scenario 1: Chinese IME preedit renders live without mutating buffer, commit edits once,
/// Ctrl+Z undoes cleanly, and Esc cancels provisional preedit cleanly.
#[test]
fn f1_01_chinese_ime_preedit_commit_undo_and_esc() {
    let project = TempProject::new("ime", "hello\n");
    let (mut rt, queue, controller, scopes) = open_live_runtime(&project, 1280.0, 820.0);
    let rev0 = controller
        .borrow()
        .active_tab()
        .map_or(0, |t| t.buffer().revision().raw());

    pump_events(
        &mut rt,
        &queue,
        [PlatformEvent::ImeComposition {
            window: WindowId::INVALID,
            composition: "nihao".to_owned(),
        }],
    );
    assert_eq!(buffer_text(&controller), "hello\n");
    assert_eq!(
        controller
            .borrow()
            .active_tab()
            .map_or(0, |t| t.buffer().revision().raw()),
        rev0,
        "IME preedit must not mutate buffer revision"
    );
    let preedit_ui = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        preedit_ui.contains("nihao"),
        "live editor must render IME preedit text, got: {preedit_ui:?}"
    );

    // Clear preedit and commit final Chinese text through real PlatformEvent::TextInput.
    pump_events(
        &mut rt,
        &queue,
        [
            PlatformEvent::ImeComposition {
                window: WindowId::INVALID,
                composition: String::new(),
            },
            PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "你好".to_owned(),
                from_ime: true,
            },
        ],
    );
    assert_eq!(buffer_text(&controller), "你好hello\n");
    let committed_ui = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        committed_ui.contains("你好"),
        "live editor must render committed Chinese text"
    );

    // Ctrl+Z undoes the committed Chinese text.
    pump_events(&mut rt, &queue, [key_down(VK_Z, MOD_CONTROL)]);
    assert_eq!(buffer_text(&controller), "hello\n");

    // Start a second preedit and cancel via Esc; buffer must remain untouched.
    pump_events(
        &mut rt,
        &queue,
        [
            PlatformEvent::ImeComposition {
                window: WindowId::INVALID,
                composition: "zhongwen".to_owned(),
            },
            key_down(VK_ESCAPE, 0),
            PlatformEvent::ImeComposition {
                window: WindowId::INVALID,
                composition: String::new(),
            },
        ],
    );
    assert_eq!(buffer_text(&controller), "hello\n");
}

/// Scenario 2: Multi-cursor / multi-occurrence selection via live Alt+J and Ctrl+Shift+L.
#[test]
fn f1_02_multi_cursor_multi_occurrence_live_flow() {
    let project = TempProject::new("multicursor", "alpha beta alpha gamma alpha\n");
    let (mut rt, queue, controller, _scopes) = open_live_runtime(&project, 1280.0, 820.0);
    controller.borrow_mut().select_byte_range(0, 5);
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

    // Under default preset, Alt+J with active selection adds the next occurrence.
    pump_events(&mut rt, &queue, [key_down(VK_J, MOD_ALT)]);
    let after_alt_j = rt
        .state()
        .unwrap_or_else(|e| panic!("state read failed: {e}"))
        .0
        .shell
        .w6
        .multi_cursor_count;
    assert_eq!(
        after_alt_j, 2,
        "Alt+J with active selection must add next occurrence"
    );

    // Ctrl+Shift+L selects all remaining occurrences.
    pump_events(&mut rt, &queue, [key_down(VK_L, MOD_CONTROL | MOD_SHIFT)]);
    let (count, extras_len) = {
        let st = rt
            .state()
            .unwrap_or_else(|e| panic!("state read failed: {e}"));
        (
            st.0.shell.w6.multi_cursor_count,
            st.0.shell.w6.editor_extra_carets.len(),
        )
    };
    assert_eq!(count, 3, "Ctrl+Shift+L must select all 3 occurrences");
    assert_eq!(extras_len, 2, "2 extra carets must be tracked");
}

/// Scenario 3: Soft wrap emits multiple visual row segments for a single long line.
#[test]
fn f1_03_soft_wrap_emits_multiple_visual_segments() {
    let long_line = format!("{}TAIL_WRAP_MARKER\n", "abcdefghij".repeat(20));
    let project = TempProject::new("softwrap", &long_line);
    let (mut rt, _queue, _controller, scopes) = open_live_runtime(&project, 640.0, 480.0);
    let lines_root = NodeKey::from_str("kode/editor/surface").child(10);
    let seg1_key = kode_editor::visual_row_node_key(lines_root, 1, 1);

    assert!(
        editor_slots_for(&rt, scopes.editor)
            .iter()
            .all(|s| s.key != seg1_key),
        "hard nowrap must not emit a second wrap segment for line 1"
    );

    rt.dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|e| panic!("toggle word wrap failed: {e}"));
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after wrap failed: {e}"));

    assert!(
        editor_slots_for(&rt, scopes.editor)
            .iter()
            .any(|s| s.key == seg1_key),
        "soft wrap must emit wrapped segment 1 for the long physical line"
    );
    let ui_text = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        ui_text.contains("TAIL_WRAP_MARKER"),
        "soft wrap must keep wrapped tail visible in rendered UI"
    );
}

/// Scenario 4: Horizontal scroll reveals the clipped tail of a long nowrap line.
#[test]
fn f1_04_horizontal_scroll_reveals_long_line_tail() {
    let long_line = format!("{}END_HSCROLL_MARKER\n", "x".repeat(240));
    let project = TempProject::new("hscroll", &long_line);
    let (mut rt, queue, controller, scopes) = open_live_runtime(&project, 800.0, 480.0);

    let initial_ui = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        !initial_ui.contains("END_HSCROLL_MARKER"),
        "initial nowrap viewport should clip the far tail at col 240"
    );

    pump_events(&mut rt, &queue, [key_down(VK_END, 0)]);
    let scroll_col = controller.borrow().active_view_state().scroll_col;
    assert!(
        scroll_col > 0,
        "pressing End on a long nowrap line must advance scroll_col"
    );
    let scrolled_ui = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        scrolled_ui.contains("END_HSCROLL_MARKER"),
        "horizontal scroll must reveal tail marker in rendered UI"
    );
}

/// Scenario 5: ASCII + CJK mixed text hit-testing lands on exact UTF-8 char boundaries.
#[test]
fn f1_05_mixed_ascii_cjk_pointer_hit_testing() {
    let project = TempProject::new("hit-mixed", "ab中文cd\n");
    let result = run_pointer_scenario(&project, PointerScenario::MixedHitTest);
    let expected: Vec<u64> = vec![0, 1, 2, 5, 8, 9, 10];
    let actual: Vec<u64> = result.clicks.iter().map(|(_, offset)| *offset).collect();
    assert_eq!(
        actual, expected,
        "mixed ASCII + CJK pointer clicks must land on exact grapheme byte offsets"
    );
}

/// Scenario 6: Shift+click range selection, replace via `TextInput`, backspace, and Ctrl+S save.
#[test]
fn f1_06_shift_selection_replace_backspace_and_save() {
    let project = TempProject::new("select-replace", "ab中文cd\n");
    let result = run_pointer_scenario(&project, PointerScenario::ShiftDragReplaceBackspace);
    assert_eq!(
        result.drag_range,
        Some((2, 8)),
        "Shift+click from byte 2 to 8 must select the two CJK characters"
    );
    assert_eq!(result.final_text, "abXcd\n");
    assert_eq!(result.saved_text, "abXcd\n");
}

/// Scenario 7: Block fold hides interior lines in rendered UI; unfold restores them.
#[test]
fn f1_07_block_fold_and_unfold() {
    let src = "fn sample() {\n    let inner = 42;\n    let tail = 99;\n}\n";
    let project = TempProject::new("fold", src);
    let (mut rt, _queue, controller, scopes) = open_live_runtime(&project, 1280.0, 820.0);
    wait_for_folds(&controller);
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after fold analysis failed: {e}"));

    let before_ui = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        before_ui.contains("let inner = 42;"),
        "unfolded editor must render inner body line"
    );

    let collapsed = controller.borrow_mut().toggle_fold(0);
    assert_eq!(collapsed, Some(true), "line 0 block must collapse");
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after fold failed: {e}"));
    let folded_ui = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        !folded_ui.contains("let inner = 42;"),
        "folded block must hide inner body line from rendered UI"
    );

    let expanded = controller.borrow_mut().toggle_fold(0);
    assert_eq!(expanded, Some(false), "line 0 block must unfold");
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after unfold failed: {e}"));
    let unfolded_ui = editor_texts_for(&rt, scopes.editor).join("\n");
    assert!(
        unfolded_ui.contains("let inner = 42;"),
        "unfolded block must restore inner body line in rendered UI"
    );
}

/// Scenario 8: Split editor renders divider, syncs edits live, and keeps pane cursor/scroll independent.
#[test]
fn f1_08_split_editor_live_sync_and_independent_cursor_scroll() {
    let mut src = String::new();
    for i in 1..=40 {
        src.push_str(&format!("let line_{i} = {i};\n"));
    }
    let project = TempProject::new("split", &src);
    let (mut rt, queue, controller, scopes) = open_live_runtime(&project, 1280.0, 820.0);

    rt.dispatch_message(WorkbenchMsg::SplitEditor)
        .unwrap_or_else(|e| panic!("split editor failed: {e}"));
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after split failed: {e}"));

    assert!(
        editor_slots_for(&rt, scopes.editor)
            .iter()
            .any(|s| s.key == SPLIT_DIVIDER_KEY),
        "split editor must emit the live split divider node"
    );

    let (primary_view, secondary_view) = {
        let wb = controller.borrow();
        let active = wb
            .active_view_id()
            .unwrap_or_else(|| panic!("active view missing"));
        let all = wb.registry_view_ids();
        let secondary = all
            .into_iter()
            .find(|vid| *vid != active)
            .unwrap_or_else(|| panic!("secondary split view missing"));
        (active, secondary)
    };
    assert_ne!(primary_view, secondary_view);

    // Move active pane cursor far down; secondary pane must retain its independent cursor.
    let target_offset = src
        .find("let line_30")
        .unwrap_or_else(|| panic!("line 30 missing")) as u64;
    controller
        .borrow_mut()
        .select_byte_range(target_offset, target_offset);
    let primary_off = controller.borrow().active_view_state().offset;
    assert_eq!(primary_off, target_offset);

    // Edit through live PlatformEvent::TextInput and save; both views share the same document buffer.
    pump_events(
        &mut rt,
        &queue,
        [PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "SYNC_".to_owned(),
            from_ime: false,
        }],
    );
    let live_text = buffer_text(&controller);
    assert!(live_text.contains("SYNC_let line_30"));
    pump_events(&mut rt, &queue, [key_down(VK_S, MOD_CONTROL)]);
    assert!(
        project
            .read_saved("src/main.rs")
            .contains("SYNC_let line_30")
    );

    // Activate secondary view and verify its cursor stayed at byte 0 independently.
    controller
        .borrow_mut()
        .activate_view(secondary_view)
        .unwrap_or_else(|e| panic!("activate secondary view failed: {e}"));
    let secondary_off = controller.borrow().active_view_state().offset;
    assert_eq!(
        secondary_off, 0,
        "secondary split pane must keep its own independent cursor offset"
    );

    // Restore primary and verify backspace removes the last inserted character.
    controller
        .borrow_mut()
        .activate_view(primary_view)
        .unwrap_or_else(|e| panic!("activate primary view failed: {e}"));
    pump_events(&mut rt, &queue, [key_down(VK_BACK, 0)]);
    assert!(!buffer_text(&controller).contains("SYNC_let line_30"));
}
