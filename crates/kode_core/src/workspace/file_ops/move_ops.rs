// @author kongweiguang

//! Native move and cross-volume publish/source-retention recovery.

use std::path::{Path, PathBuf};

use super::super::identity::{FileIdentity, TargetIdentitySnapshot};
use super::FileOpLifecycle;
use super::digest::ContentVerification;
use super::outcomes::{MoveCompletion, MoveOutcome, MoveRetention};
use super::rename::{capture_present, native_rename};
use super::transfer::{StagedCopy, capture_missing, publish_staged, stage_copy, verify_published};
use super::types::{FileOpError, FileOperation, RecoveryState};

/// Tries native rename and escalates only the platform cross-volume error.
pub(super) fn move_path(
    lifecycle: &FileOpLifecycle,
    source_relative: &Path,
    destination_relative: &Path,
) -> Result<MoveOutcome, FileOpError> {
    let source = lifecycle.resolve_mutable(source_relative, false)?;
    let destination = lifecycle.resolve_mutable(destination_relative, false)?;
    let source_expected = capture_present(&source)?;
    let destination_expected = capture_missing(&destination)?;
    match native_rename(
        lifecycle,
        &source,
        &destination,
        &source_expected,
        &destination_expected,
    ) {
        Ok(()) => Ok(MoveOutcome::Completed(MoveCompletion::new(
            source,
            destination,
            false,
        ))),
        Err(error) if is_cross_volume(&error) => {
            cross_volume_move(lifecycle, source, destination, destination_expected)
        }
        Err(error) => Err(error),
    }
}

/// Executes verified staging, publication, final source verification, and retention.
fn cross_volume_move(
    lifecycle: &FileOpLifecycle,
    source: PathBuf,
    destination: PathBuf,
    destination_expected: TargetIdentitySnapshot,
) -> Result<MoveOutcome, FileOpError> {
    let staged = stage_copy(lifecycle, &source, &destination, "kode-move")?;
    publish(
        lifecycle,
        &source,
        &destination,
        &destination_expected,
        &staged,
    )?;
    verify_published(&destination, staged.verification)
        .map_err(|error| preserved_move_error(&source, &destination, &destination, error))?;
    lifecycle
        .verify_present(&staged.source_expected)
        .map_err(|error| preserved_move_error(&source, &destination, &destination, error))?;
    retain_and_delete_source(
        lifecycle,
        source,
        destination,
        staged.source_expected,
        staged.verification,
    )
}

/// Publishes staging while retaining every known path in any error report.
fn publish(
    lifecycle: &FileOpLifecycle,
    source: &Path,
    destination: &Path,
    destination_expected: &TargetIdentitySnapshot,
    staged: &StagedCopy,
) -> Result<(), FileOpError> {
    publish_staged(
        lifecycle,
        &staged.temporary,
        destination,
        &staged.temporary_expected,
        destination_expected,
    )
    .map_err(|error| preserved_move_error(source, destination, &staged.temporary, error))
}

/// Stages source deletion so failed recursive removal can be rolled back as one artifact.
fn retain_and_delete_source(
    lifecycle: &FileOpLifecycle,
    source: PathBuf,
    destination: PathBuf,
    source_expected: TargetIdentitySnapshot,
    verification: ContentVerification,
) -> Result<MoveOutcome, FileOpError> {
    let retention = lifecycle.temporary_sibling(&source, "kode-source")?;
    let retention_expected = capture_missing(&retention)?;
    if let Err(error) = native_rename(
        lifecycle,
        &source,
        &retention,
        &source_expected,
        &retention_expected,
    ) {
        return Ok(retention_rename_failed(
            source,
            destination,
            retention,
            error,
        ));
    }
    delete_retained_source(lifecycle, source, destination, retention, verification)
}

/// Reports the actual source artifact locations after an uncertain retention rename.
fn retention_rename_failed(
    source: PathBuf,
    destination: PathBuf,
    retention: PathBuf,
    error: FileOpError,
) -> MoveOutcome {
    let source_exists = capture_present(&source).is_ok();
    let retention_exists = capture_present(&retention).is_ok();
    match (source_exists, retention_exists) {
        (true, false) => source_retained(
            source.clone(),
            destination,
            source,
            true,
            format!("source retention rename failed; original source preserved: {error}"),
        ),
        (true, true) => source_retained(
            source.clone(),
            destination,
            source,
            true,
            format!(
                "RECOVERY REQUIRED: both source names exist after {error}; retention was {retention:?}"
            ),
        ),
        (false, true) => source_retained(
            source,
            destination,
            retention,
            false,
            format!("RECOVERY REQUIRED: source exists only at the retention path after {error}"),
        ),
        (false, false) => source_retained(
            source,
            destination,
            retention,
            false,
            format!("RECOVERY REQUIRED: neither source name could be verified after {error}"),
        ),
    }
}

/// Deletes retained source and restores its original name when deletion fails.
fn delete_retained_source(
    lifecycle: &FileOpLifecycle,
    source: PathBuf,
    destination: PathBuf,
    retention: PathBuf,
    verification: ContentVerification,
) -> Result<MoveOutcome, FileOpError> {
    let identity = match capture_present(&retention) {
        Ok(snapshot) => snapshot.identity().cloned(),
        Err(error) => {
            return Ok(rollback_retained(
                lifecycle,
                source,
                destination,
                retention,
                error,
                verification,
                None,
            ));
        }
    };
    let Some(identity) = identity else {
        return Err(FileOpError::IdentityChanged(retention));
    };
    match super::delete::remove_permanent_tree(lifecycle, &retention, &identity) {
        Ok(()) => Ok(MoveOutcome::Completed(MoveCompletion::new(
            source,
            destination,
            true,
        ))),
        Err(error) => Ok(rollback_retained(
            lifecycle,
            source,
            destination,
            retention,
            error,
            verification,
            Some(&identity),
        )),
    }
}

/// Restores the original source name without ever deleting the published destination.
fn rollback_retained(
    lifecycle: &FileOpLifecycle,
    source: PathBuf,
    destination: PathBuf,
    retention: PathBuf,
    delete_error: FileOpError,
    verification: ContentVerification,
    expected_identity: Option<&FileIdentity>,
) -> MoveOutcome {
    let partially_deleted =
        expected_identity.is_some_and(|expected| match FileIdentity::capture(&retention) {
            Ok(current) => current != *expected,
            Err(_) => true,
        });
    if partially_deleted {
        return restore_source_from_destination(
            lifecycle,
            source,
            destination,
            retention,
            delete_error,
            verification,
        );
    }
    let source_expected = match capture_missing(&source) {
        Ok(snapshot) => snapshot,
        Err(_) => {
            return source_retained(
                source,
                destination,
                retention,
                false,
                format!("RECOVERY REQUIRED: {delete_error}; source path became occupied"),
            );
        }
    };
    let retention_expected = match capture_present(&retention) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return source_retained(
                source,
                destination,
                retention,
                false,
                format!("RECOVERY REQUIRED: {delete_error}; retained source missing: {error}"),
            );
        }
    };
    match native_rename(
        lifecycle,
        &retention,
        &source,
        &retention_expected,
        &source_expected,
    ) {
        Ok(()) => source_retained(
            source.clone(),
            destination,
            source,
            true,
            delete_error.to_string(),
        ),
        Err(rollback_error) => source_retained(
            source,
            destination,
            retention,
            false,
            format!("RECOVERY REQUIRED: {delete_error}; rollback failed: {rollback_error}"),
        ),
    }
}

/// Restores a partially deleted source from the already verified published destination.
fn restore_source_from_destination(
    lifecycle: &FileOpLifecycle,
    source: PathBuf,
    destination: PathBuf,
    retention: PathBuf,
    delete_error: FileOpError,
    verification: ContentVerification,
) -> MoveOutcome {
    if let Err(error) = verify_published(&destination, verification) {
        return source_retained(
            source,
            destination,
            retention,
            false,
            format!("RECOVERY REQUIRED: destination changed before source restore: {error}"),
        );
    }
    let staged = match stage_copy(lifecycle, &destination, &source, "kode-source-restore") {
        Ok(staged) => staged,
        Err(error) => {
            return source_retained(
                source,
                destination,
                retention,
                false,
                format!(
                    "RECOVERY REQUIRED: source may be partial; restore failed: {delete_error}; {error}"
                ),
            );
        }
    };
    let source_expected = match capture_missing(&source) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return source_retained(
                source,
                destination,
                retention,
                false,
                format!("RECOVERY REQUIRED: source path changed during restore: {error}"),
            );
        }
    };
    let restored = publish_staged(
        lifecycle,
        &staged.temporary,
        &source,
        &staged.temporary_expected,
        &source_expected,
    )
    .and_then(|()| verify_published(&source, staged.verification));
    match restored {
        Ok(()) => {
            let retention_state = if capture_present(&retention).is_ok() {
                format!("partial retention preserved at {retention:?}")
            } else {
                "no retention artifact remains".to_string()
            };
            source_retained(
                source.clone(),
                destination,
                source,
                true,
                format!(
                    "source was restored from destination after {delete_error}; {retention_state}"
                ),
            )
        }
        Err(error) => source_retained(
            source,
            destination,
            retention,
            false,
            format!("RECOVERY REQUIRED: source restore publication failed: {error}"),
        ),
    }
}

/// Builds the typed both-artifacts-preserved outcome.
fn source_retained(
    source: PathBuf,
    destination: PathBuf,
    retained: PathBuf,
    rollback_completed: bool,
    message: String,
) -> MoveOutcome {
    MoveOutcome::PartialSourceRetained(MoveRetention::new(
        source,
        destination,
        retained,
        rollback_completed,
        message,
    ))
}

/// Recognizes `EXDEV` and Windows `ERROR_NOT_SAME_DEVICE`, both numerically 17.
fn is_cross_volume(error: &FileOpError) -> bool {
    matches!(error, FileOpError::Io { source, .. } if source.raw_os_error() == Some(17))
}

/// Builds an explicit preserved-artifacts error after publication.
fn preserved_move_error(
    source: &Path,
    destination: &Path,
    artifact: &Path,
    error: FileOpError,
) -> FileOpError {
    FileOpError::RecoveryRequired(RecoveryState::new(
        FileOperation::Move,
        vec![
            source.to_path_buf(),
            destination.to_path_buf(),
            artifact.to_path_buf(),
        ],
        format!("move requires reconciliation; all known artifacts preserved: {error}"),
    ))
}
