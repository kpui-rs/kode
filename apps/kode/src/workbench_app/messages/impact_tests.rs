// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Regression tests ensuring Find Bar modal suppression and gutter hunk popover changes invalidate `REGION_EDITOR`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::prelude::WindowId;

use super::{ImpactSnapshot, diff_impact_snapshots};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::regions::RegionMask;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

/// Creates a disposable single-file workspace for deterministic `ImpactSnapshot` assertions.
fn temp_workbench_state() -> (PathBuf, WorkbenchState) {
    let root = std::env::temp_dir().join(format!(
        "kode-w18c-impact-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let file = root.join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("workbench: {e}"));
    controller
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    (root, state)
}

/// Verifies toggling `settings_open` while Find Bar is open marks `REGION_EDITOR` dirty both ways.
#[test]
fn settings_toggle_invalidates_editor_when_find_bar_open() {
    let (root, mut state) = temp_workbench_state();
    state.shell.w6.find_replace.open = true;

    let base = ImpactSnapshot::capture(&state);
    state.shell.settings_open = true;
    let hidden = ImpactSnapshot::capture(&state);
    assert_ne!(base.find_bar_sig, hidden.find_bar_sig);
    assert!(diff_impact_snapshots(&base, &hidden).contains(RegionMask::EDITOR));

    state.shell.settings_open = false;
    let restored = ImpactSnapshot::capture(&state);
    assert_ne!(hidden.find_bar_sig, restored.find_bar_sig);
    assert_eq!(base.find_bar_sig, restored.find_bar_sig);
    assert!(diff_impact_snapshots(&hidden, &restored).contains(RegionMask::EDITOR));

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies toggling `w6.quick_open.open` while Find Bar is open marks `REGION_EDITOR` dirty both ways.
#[test]
fn quick_open_toggle_invalidates_editor_when_find_bar_open() {
    let (root, mut state) = temp_workbench_state();
    state.shell.w6.find_replace.open = true;

    let base = ImpactSnapshot::capture(&state);
    state.shell.w6.quick_open.open = true;
    let hidden = ImpactSnapshot::capture(&state);
    assert_ne!(base.find_bar_sig, hidden.find_bar_sig);
    assert!(diff_impact_snapshots(&base, &hidden).contains(RegionMask::EDITOR));

    state.shell.w6.quick_open.open = false;
    let restored = ImpactSnapshot::capture(&state);
    assert_ne!(hidden.find_bar_sig, restored.find_bar_sig);
    assert_eq!(base.find_bar_sig, restored.find_bar_sig);
    assert!(diff_impact_snapshots(&hidden, &restored).contains(RegionMask::EDITOR));

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies legacy `w6.find_open` also invalidates `REGION_EDITOR` when modals toggle visibility.
#[test]
fn legacy_find_open_invalidates_editor_on_modal_toggle() {
    let (root, mut state) = temp_workbench_state();
    state.shell.w6.find_open = true;

    let base = ImpactSnapshot::capture(&state);
    state.shell.settings_open = true;
    let hidden = ImpactSnapshot::capture(&state);
    assert_ne!(base.find_bar_sig, hidden.find_bar_sig);
    assert!(diff_impact_snapshots(&base, &hidden).contains(RegionMask::EDITOR));

    // Opening a second modal while already suppressed must not cause spurious editor churn.
    state.shell.w6.quick_open.open = true;
    let both = ImpactSnapshot::capture(&state);
    assert_eq!(hidden.find_bar_sig, both.find_bar_sig);
    assert!(!diff_impact_snapshots(&hidden, &both).contains(RegionMask::EDITOR));

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies toggling `settings_open` or `quick_open.open` with Find Bar closed leaves `REGION_EDITOR` clean.
#[test]
fn modal_toggles_leave_editor_clean_when_find_bar_closed() {
    let (root, mut state) = temp_workbench_state();
    state.shell.w6.find_replace.open = false;
    state.shell.w6.find_open = false;

    let base = ImpactSnapshot::capture(&state);
    state.shell.settings_open = true;
    let with_settings = ImpactSnapshot::capture(&state);
    assert_eq!(base.find_bar_sig, with_settings.find_bar_sig);
    assert!(!diff_impact_snapshots(&base, &with_settings).contains(RegionMask::EDITOR));
    assert!(diff_impact_snapshots(&base, &with_settings).contains(RegionMask::OVERLAY));

    state.shell.settings_open = false;
    state.shell.w6.quick_open.open = true;
    let with_quick_open = ImpactSnapshot::capture(&state);
    assert_eq!(base.find_bar_sig, with_quick_open.find_bar_sig);
    assert!(!diff_impact_snapshots(&base, &with_quick_open).contains(RegionMask::EDITOR));
    assert!(diff_impact_snapshots(&base, &with_quick_open).contains(RegionMask::OVERLAY));

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies `W10Msg::GutterPopupOp` statically declares both `REGION_EDITOR` and `REGION_OVERLAY`.
#[test]
fn gutter_popup_op_static_mask_includes_editor_and_overlay() {
    use crate::workbench_app::messages::{WorkbenchMsg, chrome_layout::W10Msg};

    let (root, state) = temp_workbench_state();
    let snap = ImpactSnapshot::capture(&state);
    let mask = super::classify_message_impact(
        &WorkbenchMsg::W10(W10Msg::GutterPopupOp(1000)),
        &snap,
        &snap,
    );
    assert!(mask.contains(RegionMask::EDITOR));
    assert!(mask.contains(RegionMask::OVERLAY));

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies opening, stepping, hunk identity changes, and closing the gutter popup dirty `REGION_EDITOR`.
#[test]
fn gutter_popup_hunk_toggle_step_and_close_invalidate_editor() {
    use crate::workbench_app::emit::editor::gutter_diff::compute_gutter_snapshot;

    let (root, mut state) = temp_workbench_state();
    let base_text = "old_a\nkeep1\nkeep2\n";
    let cur_text = "new_a\nkeep1\nkeep2\nnew_b\nnew_c\n";
    let shifted_text = "new_a\nkeep1\nkeep2\nnew_b\nnew_c\nnew_d\n";

    // Closed popover still keeps gutter_popup_sig == 0, while live gutter bars dirty REGION_EDITOR.
    let closed_empty = ImpactSnapshot::capture(&state);
    assert_eq!(closed_empty.gutter_popup_sig, 0);
    assert_eq!(closed_empty.git_gutter_sig, 0);
    state.shell.w6.git_gutter = Some(compute_gutter_snapshot(0, 0, base_text, cur_text));
    state.shell.w6.git_gutter_path = Some("main.rs".to_owned());
    let closed_with_hunks = ImpactSnapshot::capture(&state);
    assert_eq!(closed_with_hunks.gutter_popup_sig, 0);
    assert_ne!(closed_with_hunks.git_gutter_sig, 0);
    assert!(diff_impact_snapshots(&closed_empty, &closed_with_hunks).contains(RegionMask::EDITOR));

    // Unchanged snapshot keeps signature stable and clean.
    let closed_same = ImpactSnapshot::capture(&state);
    assert_eq!(closed_with_hunks.git_gutter_sig, closed_same.git_gutter_sig);
    assert!(!diff_impact_snapshots(&closed_with_hunks, &closed_same).contains(RegionMask::EDITOR));

    // Clearing hunks resets git_gutter_sig to 0 and dirties REGION_EDITOR so stale bars clear.
    state.shell.w6.git_gutter = Some(compute_gutter_snapshot(0, 0, base_text, base_text));
    let closed_cleared = ImpactSnapshot::capture(&state);
    assert_eq!(closed_cleared.git_gutter_sig, 0);
    assert!(diff_impact_snapshots(&closed_with_hunks, &closed_cleared).contains(RegionMask::EDITOR));
    state.shell.w6.git_gutter = Some(compute_gutter_snapshot(0, 0, base_text, cur_text));

    // Open hunk 0.
    state.shell.w6.gutter_popup_hunk = Some(0);
    let open_0 = ImpactSnapshot::capture(&state);
    assert_ne!(closed_with_hunks.gutter_popup_sig, open_0.gutter_popup_sig);
    assert!(diff_impact_snapshots(&closed_with_hunks, &open_0).contains(RegionMask::EDITOR));

    // Step to hunk 1.
    state.shell.w6.gutter_popup_hunk = Some(1);
    let open_1 = ImpactSnapshot::capture(&state);
    assert_ne!(open_0.gutter_popup_sig, open_1.gutter_popup_sig);
    assert!(diff_impact_snapshots(&open_0, &open_1).contains(RegionMask::EDITOR));

    // Mutate hunk identity at same index while open.
    state.shell.w6.git_gutter = Some(compute_gutter_snapshot(0, 0, base_text, shifted_text));
    let open_1_moved = ImpactSnapshot::capture(&state);
    assert_ne!(open_1.gutter_popup_sig, open_1_moved.gutter_popup_sig);
    assert!(diff_impact_snapshots(&open_1, &open_1_moved).contains(RegionMask::EDITOR));

    // Close via op 5 (`Close` button).
    crate::workbench_app::messages::chrome_layout::reduce_gutter_popup_op(&mut state, 5);
    assert_eq!(state.shell.w6.gutter_popup_hunk, None);
    let closed_btn = ImpactSnapshot::capture(&state);
    assert_eq!(closed_btn.gutter_popup_sig, 0);
    assert!(diff_impact_snapshots(&open_1_moved, &closed_btn).contains(RegionMask::EDITOR));

    // Re-open and close via Escape handler.
    state.shell.w6.gutter_popup_hunk = Some(0);
    let reopened = ImpactSnapshot::capture(&state);
    assert!(crate::workbench_app::input::routing::handle_escape(&mut state));
    assert_eq!(state.shell.w6.gutter_popup_hunk, None);
    let closed_esc = ImpactSnapshot::capture(&state);
    assert_eq!(closed_esc.gutter_popup_sig, 0);
    assert!(diff_impact_snapshots(&reopened, &closed_esc).contains(RegionMask::EDITOR));

    let _ = std::fs::remove_dir_all(&root);
}

fn temp_git_workspace(label: &str, content: &str) -> (PathBuf, WorkbenchState) {
    let root = std::env::temp_dir().join(format!(
        "kode-w22-gutter-{label}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let run_git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?} failed");
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Test"]);
    std::fs::write(root.join("main.rs"), content).unwrap_or_else(|e| panic!("write: {e}"));
    run_git(&["add", "main.rs"]);
    run_git(&["commit", "-m", "init"]);
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("workbench: {e}"));
    controller
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    (root, state)
}

/// Verifies `poll_gutter_async` and live buffer edits recompute hunks and dirty `REGION_EDITOR`.
#[test]
fn live_gutter_poll_edit_and_revert_hunk_update_and_clear_editor_bars() {
    use crate::workbench_app::emit::editor::gutter_diff;

    let base_text = "fn main() {\n    let x = 1;\n}\n";
    let (root, mut state) = temp_git_workspace("live-edit", base_text);
    gutter_diff::enqueue_head_blob_for_test(&state, "main.rs", base_text);
    let before_poll = ImpactSnapshot::capture(&state);
    assert!(gutter_diff::poll_gutter_async(&mut state));
    assert_eq!(
        state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()),
        Some(0)
    );
    let clean_snap = ImpactSnapshot::capture(&state);
    assert_eq!(clean_snap.git_gutter_sig, 0);

    // Editing a small buffer (<= 1000 lines) recomputes gutter bars and dirties REGION_EDITOR.
    let edited = "fn main() {\n    let x = 999;\n}\n";
    {
        let mut c = state.controller.borrow_mut();
        let len = c.active_tab().map_or(0, |t| t.buffer().len());
        c.select_byte_range(0, len);
        let _ = c.replace_selection_or_insert(edited);
    }
    assert!(gutter_diff::refresh_active_gutter_if_stale(&mut state));
    let edited_snap = ImpactSnapshot::capture(&state);
    assert_ne!(before_poll.git_gutter_sig, edited_snap.git_gutter_sig);
    assert_ne!(edited_snap.git_gutter_sig, 0);
    assert!(diff_impact_snapshots(&clean_snap, &edited_snap).contains(RegionMask::EDITOR));
    assert_eq!(
        state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()),
        Some(1)
    );
    // Unchanged revision short-circuits immediately in O(1).
    assert!(!gutter_diff::refresh_active_gutter_if_stale(&mut state));

    // Revert Hunk restores the original line and clears gutter hunks + git_gutter_sig.
    state.shell.w6.gutter_popup_hunk = Some(0);
    crate::workbench_app::messages::chrome_layout::reduce_gutter_popup_op(&mut state, 2);
    let reverted_text = state
        .controller
        .borrow()
        .active_tab()
        .and_then(|t| t.buffer().read_text().ok())
        .unwrap_or_default();
    assert_eq!(reverted_text, base_text);
    assert_eq!(
        state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()),
        Some(0)
    );
    let reverted_snap = ImpactSnapshot::capture(&state);
    assert_eq!(reverted_snap.git_gutter_sig, 0);
    assert!(diff_impact_snapshots(&edited_snap, &reverted_snap).contains(RegionMask::EDITOR));

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies large buffers (> 2000 lines) skip synchronous full-file diffing on keystrokes.
#[test]
fn large_buffer_keystroke_skips_sync_gutter_diff_until_save() {
    use crate::workbench_app::emit::editor::gutter_diff;

    let base_text: String = (0..2100).map(|i| format!("let line_{i} = {i};\n")).collect();
    let (root, mut state) = temp_git_workspace("large-skip", &base_text);
    gutter_diff::enqueue_head_blob_for_test(&state, "main.rs", &base_text);
    let _ = gutter_diff::poll_gutter_async(&mut state);
    assert_eq!(
        state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()),
        Some(0)
    );

    // Unsaved keystroke on a > 2000-line file must skip sync full-file diffing.
    {
        let mut c = state.controller.borrow_mut();
        c.select_byte_range(0, 0);
        let _ = c.replace_selection_or_insert("// edited\n");
    }
    assert!(!gutter_diff::refresh_active_gutter_if_stale(&mut state));
    assert_eq!(
        state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()),
        Some(0)
    );

    // Explicit Save recomputes the gutter snapshot cleanly.
    {
        let mut c = state.controller.borrow_mut();
        c.save_active().unwrap_or_else(|e| panic!("save failed: {e}"));
    }
    assert!(gutter_diff::refresh_active_gutter_if_stale(&mut state));
    assert!(
        state
            .shell
            .w6
            .git_gutter
            .as_ref()
            .is_some_and(|s| !s.hunks().is_empty())
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies adding, moving, and collapsing multi-cursors deterministically invalidates `EDITOR | STATUS`.
#[test]
fn multicursor_changes_invalidate_editor_and_status_regions() {
    let (root, mut state) = temp_workbench_state();
    state.shell.w6.multi_cursor_count = 0;
    let base_zero = ImpactSnapshot::capture(&state);
    state.shell.w6.multi_cursor_count = 1;
    let base_one = ImpactSnapshot::capture(&state);
    assert_eq!(base_zero.multicursor_sig, base_one.multicursor_sig);
    assert!(!diff_impact_snapshots(&base_zero, &base_one).contains(RegionMask::STATUS));

    // Add one extra caret.
    state.shell.w6.editor_extra_carets = vec![5];
    state.shell.w6.multi_cursor_count = 2;
    let added = ImpactSnapshot::capture(&state);
    assert_ne!(base_one.multicursor_sig, added.multicursor_sig);
    let add_mask = diff_impact_snapshots(&base_one, &added);
    assert!(add_mask.contains(RegionMask::EDITOR));
    assert!(add_mask.contains(RegionMask::STATUS));

    // Move caret position without changing caret count.
    state.shell.w6.editor_extra_carets = vec![9];
    let moved = ImpactSnapshot::capture(&state);
    assert_ne!(added.multicursor_sig, moved.multicursor_sig);
    let move_mask = diff_impact_snapshots(&added, &moved);
    assert!(move_mask.contains(RegionMask::EDITOR));
    assert!(move_mask.contains(RegionMask::STATUS));

    // Collapse back to single cursor.
    state.shell.w6.editor_extra_carets.clear();
    state.shell.w6.multi_cursor_count = 1;
    let collapsed = ImpactSnapshot::capture(&state);
    assert_eq!(base_one.multicursor_sig, collapsed.multicursor_sig);
    let collapse_mask = diff_impact_snapshots(&moved, &collapsed);
    assert!(collapse_mask.contains(RegionMask::EDITOR));
    assert!(collapse_mask.contains(RegionMask::STATUS));

    let _ = std::fs::remove_dir_all(&root);
}

/// Verifies plain typing and vertical scrolling in a normal `.rs` file only dirty minimal regions
/// and skip inactive blame/preview work.
#[test]
fn typing_and_vertical_scroll_only_invalidate_minimal_editor_regions() {
    use crate::workbench_app::emit::editor::gutter_diff;

    let root = std::env::temp_dir().join(format!(
        "kode-w57-impact-minimal-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let src: String = (0..120).map(|i| format!("let line_{i} = {i};\n")).collect();
    std::fs::write(root.join("main.rs"), src).unwrap_or_else(|e| panic!("write: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("workbench: {e}"));
    controller
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);

    // Idle async gutter poll with no pending results must short-circuit cleanly.
    assert!(!gutter_diff::poll_gutter_async(&mut state));

    // Plain typing invalidates only EDITOR and STATUS (never LEFT/RIGHT/BOTTOM/TOPBAR/OVERLAY/ROOT).
    let before_type = ImpactSnapshot::capture(&state);
    {
        let mut c = state.controller.borrow_mut();
        let _ = c.replace_selection_or_insert("a");
    }
    let after_type = ImpactSnapshot::capture(&state);
    let type_mask = diff_impact_snapshots(&before_type, &after_type);
    assert!(type_mask.contains(RegionMask::EDITOR), "typing must dirty EDITOR");
    assert!(type_mask.contains(RegionMask::STATUS), "typing must dirty STATUS");
    for forbidden in [
        RegionMask::ROOT,
        RegionMask::TOPBAR,
        RegionMask::LEFT,
        RegionMask::RIGHT,
        RegionMask::BOTTOM,
        RegionMask::OVERLAY,
    ] {
        assert!(!type_mask.contains(forbidden), "typing dirtied unexpected region: {forbidden:?}");
    }

    // Vertical scrolling invalidates only EDITOR and skips inactive Markdown preview metric sync.
    let before_scroll = ImpactSnapshot::capture(&state);
    {
        let mut c = state.controller.borrow_mut();
        let (scrolled, _) = c.scroll_active_by_px(88.0, 20);
        assert!(scrolled);
        assert!(!c.sync_preview_from_source());
    }
    let after_scroll = ImpactSnapshot::capture(&state);
    let scroll_mask = diff_impact_snapshots(&before_scroll, &after_scroll);
    assert!(scroll_mask.contains(RegionMask::EDITOR), "scroll must dirty EDITOR");
    for forbidden in [
        RegionMask::ROOT,
        RegionMask::TOPBAR,
        RegionMask::LEFT,
        RegionMask::RIGHT,
        RegionMask::BOTTOM,
        RegionMask::STATUS,
        RegionMask::OVERLAY,
    ] {
        assert!(!scroll_mask.contains(forbidden), "scroll dirtied unexpected region: {forbidden:?}");
    }

    let _ = std::fs::remove_dir_all(&root);
}
