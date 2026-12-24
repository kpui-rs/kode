// @author kongweiguang
#![deny(unsafe_code)]

use std::path::PathBuf;

use kode_buffer::{BufferError, DocumentRevision, SaveOutcome, SavePhase};

use super::*;

fn record(outcome: &SaveOutcome) -> SaveStatusRecord {
    SaveStatusRecord::new(DocumentId::new(9), ResourceId::new(4), outcome)
}

#[test]
fn every_save_outcome_has_typed_status_and_notice() {
    let revision = DocumentRevision::new(3);
    let path = PathBuf::from("saved.rs");
    let committed = record(&SaveOutcome::Committed { revision });
    assert_eq!(committed.status().label(), "committed");
    assert!(!committed.status().is_pending_publication());

    let remap = record(&SaveOutcome::CommittedRemapPending {
        revision,
        path: path.clone(),
    });
    assert_eq!(remap.status().label(), "remap-pending");
    assert!(remap.status().is_pending_publication());
    assert!(remap.notice().contains("pending"));

    let uncertain = record(&SaveOutcome::CommittedDurabilityUncertain {
        saved_revision: revision,
        current_revision: DocumentRevision::new(4),
        dirty: true,
    });
    assert_eq!(uncertain.status().label(), "durability-uncertain");
    assert!(uncertain.status().is_pending_publication());
    assert!(uncertain.notice().contains("uncertain"));

    let aborted = record(&SaveOutcome::Aborted {
        phase: SavePhase::Validating,
        error: BufferError::ExternalConflict,
    });
    assert!(matches!(
        aborted.status(),
        SaveStatus::Aborted {
            reason: SaveAbortReason::Conflict,
            ..
        }
    ));
    assert!(!aborted.status().is_pending_publication());
    assert!(aborted.notice().contains("Dirty state was preserved"));

    let recovery = record(&SaveOutcome::RecoveryRequired { revision, path });
    assert_eq!(recovery.status().label(), "recovery-required");
    assert!(recovery.status().is_pending_publication());
    assert!(recovery.notice().contains("WAL and backup notices"));
}

#[test]
fn abort_classification_preserves_permission_validation_and_cancel() {
    for (error, expected) in [
        (BufferError::IoFailure, SaveAbortReason::Permission),
        (BufferError::InvalidText, SaveAbortReason::Validation),
        (BufferError::Cancelled, SaveAbortReason::Cancel),
    ] {
        let record = record(&SaveOutcome::Aborted {
            phase: SavePhase::Writing,
            error,
        });
        assert!(matches!(
            record.status(),
            SaveStatus::Aborted { reason, .. } if *reason == expected
        ));
    }
}
