// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Regression tests ensuring modal suppression of the floating Find Bar invalidates `REGION_EDITOR`.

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
