// @author kongweiguang
#![deny(unsafe_code)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use kode_buffer::{DocumentRevision, SaveOutcome};
use kode_core::WorkbenchSettings;
use kode_core::services::CloseBlockerCategory;
use kpui::CloseDecision;
use kpui::prelude::Application;
use kpui::types::WindowId;

use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

use super::{TempWorkspace, append_active, startup_workbench};

/// Builds one workbench with exactly one blocker in every close category.
fn all_blockers_workbench() -> (TempWorkspace, KodeWorkbench) {
    let (workspace, mut workbench) = startup_workbench();
    let (document_id, resource_id) = {
        let document = workbench
            .document_registry()
            .active_document()
            .unwrap_or_else(|| panic!("active document missing"));
        (document.document_id(), document.resource_id())
    };
    append_active(&mut workbench, "\n// close must preserve this edit\n");
    workbench
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("loopback terminal open failed: {error}"));
    workbench.force_pending_wal_for_test(document_id);
    workbench.record_save_outcome(
        document_id,
        resource_id,
        &SaveOutcome::CommittedRemapPending {
            revision: DocumentRevision::new(1),
            path: PathBuf::from("main.rs"),
        },
    );
    (workspace, workbench)
}

#[test]
fn clean_close_is_allowed_without_approval() {
    let (_workspace, mut workbench) = startup_workbench();
    let report = workbench.evaluate_close();
    assert!(report.is_clean(), "unexpected close blockers: {report:?}");
    assert_eq!(workbench.resolve_close(false), CloseDecision::Allow);
    assert_eq!(workbench.resolve_close(true), CloseDecision::Allow);
}

#[test]
fn close_report_collects_all_four_categories_and_veto_preserves_state() {
    let (_workspace, mut workbench) = all_blockers_workbench();
    let report = workbench.evaluate_close();
    assert_eq!(report.dirty_documents().len(), 1);
    assert_eq!(report.pending_publications().len(), 1);
    assert_eq!(report.active_terminals().len(), 1);
    assert_eq!(report.pending_wal_writes().len(), 1);
    assert_eq!(
        report.dirty_documents()[0].category(),
        CloseBlockerCategory::DirtyDocument
    );
    assert_eq!(
        report.pending_publications()[0].category(),
        CloseBlockerCategory::PendingPublication
    );
    assert_eq!(
        report.active_terminals()[0].category(),
        CloseBlockerCategory::ActiveTerminal
    );
    assert_eq!(
        report.pending_wal_writes()[0].category(),
        CloseBlockerCategory::PendingWalWrite
    );

    let document_count = workbench.document_registry().document_count();
    assert_eq!(workbench.resolve_close(false), CloseDecision::Veto);
    assert!(
        workbench
            .active_buffer()
            .is_some_and(|buffer| buffer.is_dirty())
    );
    assert!(workbench.domain_summary().2);
    assert_eq!(
        workbench.document_registry().document_count(),
        document_count
    );
    assert_eq!(workbench.resolve_close(true), CloseDecision::Allow);
    assert_eq!(workbench.resolve_close(true), CloseDecision::Allow);
    assert!(workbench.pending_close_report().is_none());
}

#[test]
fn native_close_retains_report_until_cancel_or_approval() {
    let (_workspace, workbench) = all_blockers_workbench();
    let controller = Rc::new(RefCell::new(workbench));
    let mut app = WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new());
    let mut state = app.initial_state();
    let document_count = controller.borrow().document_registry().document_count();

    assert_eq!(
        app.on_close_requested(&mut state, WindowId::INVALID),
        CloseDecision::Veto
    );
    {
        let workbench = controller.borrow();
        let report = workbench
            .pending_close_report()
            .unwrap_or_else(|| panic!("native veto did not retain its report"));
        assert_eq!(report.dirty_documents().len(), 1);
        assert_eq!(report.pending_publications().len(), 1);
        assert_eq!(report.active_terminals().len(), 1);
        assert_eq!(report.pending_wal_writes().len(), 1);
        assert!(
            workbench
                .active_buffer()
                .is_some_and(|buffer| buffer.is_dirty())
        );
        assert!(workbench.domain_summary().2);
        assert_eq!(
            workbench.document_registry().document_count(),
            document_count
        );
    }

    controller.borrow_mut().cancel_pending_close();
    assert!(controller.borrow().pending_close_report().is_none());
    assert_eq!(
        app.on_close_requested(&mut state, WindowId::INVALID),
        CloseDecision::Veto
    );
    assert!(controller.borrow().pending_close_report().is_some());
    assert_eq!(
        controller.borrow_mut().approve_pending_close(),
        CloseDecision::Allow
    );
    assert!(controller.borrow().pending_close_report().is_none());
}
