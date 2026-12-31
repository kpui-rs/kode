// @author kongweiguang

//! Deterministic state-machine tests for single-owner blocking overlay mutual exclusion.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::prelude::WindowId;

use super::{
    TopmostOverlay, active_blocking_owners, dismiss_other_overlays_except, dismiss_overlay,
    has_blocking_overlay, resolve_topmost,
};
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::emit::statusbar::pickers::StatusbarPickerKind;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, BlockingOverlayKind, PopupKind};

static NEXT_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn test_state(label: &str) -> (WorkbenchState, std::path::PathBuf) {
    let seq = NEXT_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-a2-overlay-stack-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let controller =
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init failed: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    (state, dir)
}

#[test]
fn opening_eol_picker_dismisses_branch_popup() {
    let (mut state, dir) = test_state("eol-vs-branch");
    state.shell.open_popup = Some(PopupKind::Branch);
    state.shell.active_input = ActiveInput::BranchFilter;
    assert_eq!(active_blocking_owners(&state), 1);

    // Open status bar EOL picker while enforcing single ownership.
    state.shell.statusbar_picker.open = Some(StatusbarPickerKind::Eol);
    dismiss_other_overlays_except(&mut state, BlockingOverlayKind::StatusbarPicker);

    assert_eq!(state.shell.open_popup, None);
    assert_eq!(
        state.shell.statusbar_picker.open,
        Some(StatusbarPickerKind::Eol)
    );
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert_eq!(active_blocking_owners(&state), 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn opening_settings_dismisses_find_in_files() {
    let (mut state, dir) = test_state("settings-vs-fif");
    state.shell.w6.find_in_files_open = true;
    state.shell.active_input = ActiveInput::Search;
    assert_eq!(active_blocking_owners(&state), 1);

    state.shell.settings_open = true;
    dismiss_other_overlays_except(&mut state, BlockingOverlayKind::Settings);

    assert!(!state.shell.w6.find_in_files_open);
    assert!(state.shell.settings_open);
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert!(active_blocking_owners(&state) <= 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn opening_branch_popup_dismisses_eol_picker() {
    let (mut state, dir) = test_state("branch-vs-eol");
    state.shell.statusbar_picker.open = Some(StatusbarPickerKind::Eol);
    assert_eq!(active_blocking_owners(&state), 1);

    state.shell.open_popup = Some(PopupKind::Branch);
    dismiss_other_overlays_except(&mut state, BlockingOverlayKind::Popup);

    assert_eq!(state.shell.statusbar_picker.open, None);
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
    assert!(active_blocking_owners(&state) <= 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn repeated_escape_drains_all_blocking_overlays_to_zero() {
    let (mut state, dir) = test_state("drain-all");
    state.shell.settings_open = true;
    state.shell.open_popup = Some(PopupKind::Branch);
    state.shell.statusbar_picker.open = Some(StatusbarPickerKind::Eol);
    state.shell.w6.find_in_files_open = true;
    state.shell.w6.quick_open.open = true;
    state.shell.breadcrumb_dropdown.open = true;
    state.shell.w6.editor_context_menu = Some((12.0, 24.0));
    state.shell.plugin_gui.consent_dialog_open = true;

    assert!(active_blocking_owners(&state) >= 8);
    assert!(has_blocking_overlay(&state));

    let mut steps = 0;
    while let Some(top) = resolve_topmost(&state) {
        assert!(dismiss_overlay(&mut state, top));
        steps += 1;
        assert!(steps <= 32, "overlay dismissal must converge in bounded steps");
    }

    assert_eq!(active_blocking_owners(&state), 0);
    assert!(!has_blocking_overlay(&state));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn settings_and_popup_priority_order_is_deterministic() {
    let (mut state, dir) = test_state("priority-order");
    state.shell.settings_open = true;
    state.shell.open_popup = Some(PopupKind::Branch);
    state.shell.statusbar_picker.open = Some(StatusbarPickerKind::Eol);

    // Settings always wins over BranchPopup and StatusbarPicker.
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::Settings));
    assert!(has_blocking_overlay(&state));

    assert!(dismiss_overlay(&mut state, TopmostOverlay::Settings));
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::BranchPopup));
    assert!(dismiss_overlay(&mut state, TopmostOverlay::BranchPopup));
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::ContextMenu));
    assert!(dismiss_overlay(&mut state, TopmostOverlay::ContextMenu));
    assert_eq!(resolve_topmost(&state), None);
    assert!(!has_blocking_overlay(&state));

    let _ = fs::remove_dir_all(&dir);
}
