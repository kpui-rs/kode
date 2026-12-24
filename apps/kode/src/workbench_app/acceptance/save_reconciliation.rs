// @author kongweiguang
#![deny(unsafe_code)]

use std::path::PathBuf;

use kode_buffer::{BufferError, DocumentRevision, SaveOutcome, SavePhase};
use kode_core::services::{DocumentId, ResourceId, SaveAbortReason, SaveStatus};
use kpui::CloseDecision;

use crate::workbench_app::KodeWorkbench;

use super::{append_active, startup_workbench};

/// Returns the active document's stable registry identities for outcome injection.
fn active_identity(workbench: &KodeWorkbench) -> (DocumentId, ResourceId) {
    let document = workbench
        .document_registry()
        .active_document()
        .unwrap_or_else(|| panic!("active document missing"));
    (document.document_id(), document.resource_id())
}

/// Injects one outcome through the same typed reconciliation entry used by real saves.
fn reconcile(workbench: &mut KodeWorkbench, outcome: &SaveOutcome) {
    let (document_id, resource_id) = active_identity(workbench);
    workbench.record_save_outcome(document_id, resource_id, outcome);
}

#[test]
fn committed_and_uncertain_outcomes_update_pending_status() {
    let (_workspace, mut workbench) = startup_workbench();
    let revision = DocumentRevision::new(4);
    let path = PathBuf::from("saved.rs");

    reconcile(&mut workbench, &SaveOutcome::Committed { revision });
    assert_eq!(
        workbench
            .last_save_status()
            .map(|record| record.status().label()),
        Some("committed")
    );
    assert!(workbench.pending_save_issues().is_empty());

    reconcile(
        &mut workbench,
        &SaveOutcome::CommittedRemapPending { revision, path },
    );
    assert!(matches!(
        workbench.last_save_status().map(|record| record.status()),
        Some(SaveStatus::CommittedRemapPending { .. })
    ));
    assert_eq!(workbench.pending_save_issues().len(), 1);
    assert_eq!(workbench.inspect_summary().save_status, "remap-pending");

    reconcile(
        &mut workbench,
        &SaveOutcome::CommittedDurabilityUncertain {
            saved_revision: revision,
            current_revision: DocumentRevision::new(5),
            dirty: true,
        },
    );
    assert!(matches!(
        workbench.last_save_status().map(|record| record.status()),
        Some(SaveStatus::CommittedDurabilityUncertain { dirty: true, .. })
    ));
    assert_eq!(workbench.pending_save_issues().len(), 1);
}

#[test]
fn aborted_and_recovery_outcomes_preserve_dirty_state_and_notices() {
    let (_workspace, mut workbench) = startup_workbench();
    append_active(&mut workbench, "\n// preserve this dirty state\n");
    let revision = DocumentRevision::new(4);

    reconcile(
        &mut workbench,
        &SaveOutcome::Aborted {
            phase: SavePhase::Validating,
            error: BufferError::ExternalConflict,
        },
    );
    assert!(matches!(
        workbench.last_save_status().map(|record| record.status()),
        Some(SaveStatus::Aborted {
            reason: SaveAbortReason::Conflict,
            ..
        })
    ));
    assert!(workbench.pending_save_issues().is_empty());
    assert!(
        workbench
            .active_buffer()
            .is_some_and(|buffer| buffer.is_dirty())
    );

    reconcile(
        &mut workbench,
        &SaveOutcome::RecoveryRequired {
            revision,
            path: PathBuf::from("saved.rs"),
        },
    );
    let recovery = workbench
        .last_save_status()
        .unwrap_or_else(|| panic!("recovery status missing"));
    assert!(matches!(
        recovery.status(),
        SaveStatus::RecoveryRequired { .. }
    ));
    assert!(recovery.notice().contains("WAL and backup notices"));
    assert_eq!(workbench.pending_save_issues().len(), 1);

    reconcile(&mut workbench, &SaveOutcome::Committed { revision });
    assert!(workbench.pending_save_issues().is_empty());
    assert_eq!(workbench.inspect_summary().save_status, "committed");
}

#[test]
fn aborted_retry_preserves_unresolved_publication_and_close_veto() {
    let (_workspace, mut workbench) = startup_workbench();
    let (document_id, resource_id) = active_identity(&workbench);
    let revision = DocumentRevision::new(4);
    workbench.record_save_outcome(
        document_id,
        resource_id,
        &SaveOutcome::CommittedDurabilityUncertain {
            saved_revision: revision,
            current_revision: DocumentRevision::new(5),
            dirty: true,
        },
    );
    workbench.record_save_outcome(
        document_id,
        resource_id,
        &SaveOutcome::Aborted {
            phase: SavePhase::Publishing,
            error: BufferError::IoFailure,
        },
    );

    assert!(matches!(
        workbench.last_save_status().map(|record| record.status()),
        Some(SaveStatus::Aborted { .. })
    ));
    assert_eq!(workbench.pending_save_issues().len(), 1);
    let report = workbench.evaluate_close();
    assert_eq!(report.pending_publications().len(), 1);
    assert_eq!(workbench.resolve_close(false), CloseDecision::Veto);

    workbench.resolve_publication_issue(document_id);
    assert!(workbench.pending_save_issues().is_empty());
    assert!(workbench.evaluate_close().pending_publications().is_empty());
}
