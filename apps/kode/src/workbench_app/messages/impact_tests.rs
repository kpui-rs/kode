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

    // Closed state must ignore background gutter snapshot updates without dirtying EDITOR.
    let closed_empty = ImpactSnapshot::capture(&state);
    assert_eq!(closed_empty.gutter_popup_sig, 0);
    state.shell.w6.git_gutter = Some(compute_gutter_snapshot(0, 0, base_text, cur_text));
    let closed_with_hunks = ImpactSnapshot::capture(&state);
    assert_eq!(closed_with_hunks.gutter_popup_sig, 0);
    assert!(!diff_impact_snapshots(&closed_empty, &closed_with_hunks).contains(RegionMask::EDITOR));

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
