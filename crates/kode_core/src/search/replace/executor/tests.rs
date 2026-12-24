// @author kongweiguang

//! Regression tests for exhaustive save-outcome classification.

use std::path::PathBuf;

use kode_buffer::{BufferError, DocumentRevision, SaveOutcome, SavePhase};

use crate::search::{ReplaceItemOutcome, StaleReason};

use super::map_save_outcome;

/// Checks that partial notices retain their applied count and explicit reason.
fn assert_partial(outcome: ReplaceItemOutcome, notice: &str) {
    match outcome {
        ReplaceItemOutcome::Partial { applied, error } => {
            assert_eq!(applied, 2);
            assert!(error.contains(notice), "missing {notice:?} in {error:?}");
        }
        other => panic!("expected Partial, got {other:?}"),
    }
}

#[test]
fn committed_save_is_the_only_clean_replaced_outcome() {
    let outcome = map_save_outcome(
        SaveOutcome::Committed {
            revision: DocumentRevision::new(7),
        },
        2,
    );
    assert_eq!(outcome, ReplaceItemOutcome::Replaced);
}

#[test]
fn post_commit_save_states_are_partial_with_notices() {
    assert_partial(
        map_save_outcome(
            SaveOutcome::CommittedRemapPending {
                revision: DocumentRevision::new(7),
                path: PathBuf::from("pending.txt"),
            },
            2,
        ),
        "remap",
    );
    assert_partial(
        map_save_outcome(
            SaveOutcome::CommittedDurabilityUncertain {
                saved_revision: DocumentRevision::new(7),
                current_revision: DocumentRevision::new(8),
                dirty: true,
            },
            2,
        ),
        "durability",
    );
}

#[test]
fn aborted_and_recovery_save_states_are_not_reported_as_replaced() {
    let aborted = map_save_outcome(
        SaveOutcome::Aborted {
            phase: SavePhase::Publishing,
            error: BufferError::IoFailure,
        },
        2,
    );
    assert!(matches!(aborted, ReplaceItemOutcome::Failed { .. }));

    let conflict = map_save_outcome(
        SaveOutcome::Aborted {
            phase: SavePhase::Validating,
            error: BufferError::ExternalConflict,
        },
        2,
    );
    assert!(matches!(
        conflict,
        ReplaceItemOutcome::Stale {
            reason: StaleReason::FingerprintMismatch
        }
    ));

    let recovery = map_save_outcome(
        SaveOutcome::RecoveryRequired {
            revision: DocumentRevision::new(7),
            path: PathBuf::from("recovery.txt"),
        },
        2,
    );
    match recovery {
        ReplaceItemOutcome::Failed { error } => assert!(error.contains("recovery")),
        other => panic!("expected recovery failure, got {other:?}"),
    }
}
