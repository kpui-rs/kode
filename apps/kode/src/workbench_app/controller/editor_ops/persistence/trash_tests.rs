// @author kongweiguang
#![deny(unsafe_code)]

//! DD-08 regression tests for E0-009 trash escalation, directory reconciliation, and gen fencing.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::TrashOutcome;
use kpui::prelude::WindowId;

use super::TrashAttemptOutcome;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::statusbar::actions::{StatusbarMsg, reduce_statusbar};
use crate::workbench_app::emit::statusbar::pickers::PermanentDeleteConfirmState;
use crate::workbench_app::messages::WorkbenchState;

static NEXT_TRASH_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_ws(tag: &str) -> PathBuf {
    let seq = NEXT_TRASH_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-dd08-tr-{tag}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

#[test]
fn trash_unavailable_escalates_only_on_unavailable_and_reconciles_directory_views() {
    let dir = temp_ws("perm-delete");
    fs::write(dir.join("victim.txt"), "bye").unwrap_or_else(|e| panic!("write: {e}"));
    fs::write(dir.join("keep.txt"), "stay").unwrap_or_else(|e| panic!("write keep: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let ws_gen = wb.workspace_gen();
    let victim_doc = wb
        .open_file("victim.txt")
        .unwrap_or_else(|e| panic!("open: {e}"))
        .document_id();

    for non_escalating in [
        TrashOutcome::PermissionDenied,
        TrashOutcome::Cancelled,
        TrashOutcome::SourceChanged,
        TrashOutcome::OutcomeUncertain,
        TrashOutcome::Failed,
    ] {
        wb.explorer_ops_mut()
            .state_mut()
            .request_trash("victim.txt", false, ws_gen)
            .unwrap_or_else(|e| panic!("request_trash: {e}"));
        let outcome = wb.attempt_explorer_trash_with(ws_gen, |_| non_escalating);
        assert!(
            matches!(outcome, TrashAttemptOutcome::Failed(_)),
            "{non_escalating:?} must never escalate to permanent delete"
        );
    }

    wb.explorer_ops_mut()
        .state_mut()
        .request_trash("victim.txt", false, ws_gen)
        .unwrap_or_else(|e| panic!("request_trash: {e}"));
    assert_eq!(
        wb.attempt_explorer_trash_with(ws_gen, |_| TrashOutcome::Unavailable),
        TrashAttemptOutcome::UnavailableNeedsPermanentConfirm {
            path: "victim.txt".to_string(),
            is_dir: false,
        }
    );
    assert!(dir.join("victim.txt").exists());
    assert!(wb.confirm_permanent_delete("../escape", false, ws_gen).is_err());
    assert!(wb.confirm_permanent_delete(".", true, ws_gen).is_err());
    assert_eq!(
        wb.confirm_permanent_delete("victim.txt", false, ws_gen),
        Ok("victim.txt".to_string())
    );
    assert!(!dir.join("victim.txt").exists());
    assert!(dir.join("keep.txt").exists());
    assert!(wb.registry.views_for_document(victim_doc).is_empty());

    // Trashing a directory must reconcile and close clean open views for its descendants.
    fs::create_dir_all(dir.join("sub")).unwrap_or_else(|e| panic!("mkdir sub: {e}"));
    fs::write(dir.join("sub/child.txt"), "inside").unwrap_or_else(|e| panic!("write child: {e}"));
    let child_doc = wb
        .open_file("sub/child.txt")
        .unwrap_or_else(|e| panic!("open child: {e}"))
        .document_id();
    wb.explorer_ops_mut()
        .state_mut()
        .request_trash("sub", true, ws_gen)
        .unwrap_or_else(|e| panic!("request_trash dir: {e}"));
    assert_eq!(
        wb.attempt_explorer_trash_with(ws_gen, |_| TrashOutcome::Trashed),
        TrashAttemptOutcome::Trashed("sub".to_string())
    );
    assert!(wb.registry.views_for_document(child_doc).is_empty());

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn permanent_delete_confirm_rejects_stale_expected_gen_and_cancel_clears_trash_state() {
    let dir = temp_ws("perm-delete-gen");
    fs::write(dir.join("precious.txt"), "keep").unwrap_or_else(|e| panic!("write: {e}"));
    let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let ws_gen = wb.workspace_gen();
    let controller = Rc::new(RefCell::new(wb));
    let mut state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);

    state.shell.statusbar_picker.permanent_delete_confirm = Some(PermanentDeleteConfirmState {
        path: "precious.txt".to_string(),
        is_dir: false,
        expected_gen: ws_gen.saturating_add(99),
        focused_cancel: true,
    });
    assert_eq!(
        reduce_statusbar(&mut state, StatusbarMsg::PermanentDeleteConfirm),
        Ok(())
    );
    assert!(
        dir.join("precious.txt").exists(),
        "stale expected_gen must never permanently delete a file in the current workspace"
    );

    // Cancelling the 2nd-stage modal clears any lingering pending trash confirmation as well.
    controller
        .borrow_mut()
        .explorer_ops_mut()
        .state_mut()
        .request_trash("precious.txt", false, ws_gen)
        .unwrap_or_else(|e| panic!("request_trash: {e}"));
    state.shell.statusbar_picker.permanent_delete_confirm = Some(PermanentDeleteConfirmState {
        path: "precious.txt".to_string(),
        is_dir: false,
        expected_gen: ws_gen,
        focused_cancel: true,
    });
    assert_eq!(
        reduce_statusbar(&mut state, StatusbarMsg::PermanentDeleteCancel),
        Ok(())
    );
    assert!(state.shell.statusbar_picker.permanent_delete_confirm.is_none());
    assert!(
        controller
            .borrow_mut()
            .explorer_ops_mut()
            .state_mut()
            .trash_confirmation()
            .is_none()
    );

    drop(state);
    drop(controller);
    let _ = fs::remove_dir_all(&dir);
}
