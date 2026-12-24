// @author kongweiguang

//! Native move and cross-volume publish/source-retention recovery.

mod recovery;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use super::super::identity::TargetIdentitySnapshot;
use super::FileOpLifecycle;
use super::digest::{ContentVerification, VerificationDiff, capture};
use super::outcomes::{MoveCompletion, MoveOutcome, MoveRetention};
use super::rename::native_rename;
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
    let source_expected = super::rename::capture_present(&source)?;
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

/// Executes verified staging, publication, full source comparison, and retention.
fn cross_volume_move(
    lifecycle: &FileOpLifecycle,
    source: PathBuf,
    destination: PathBuf,
    destination_expected: TargetIdentitySnapshot,
) -> Result<MoveOutcome, FileOpError> {
    super::protection::ensure_tree(lifecycle, &source)?;
    let staged = stage_copy(lifecycle, &source, &destination, "kode-move")?;
    publish(
        lifecycle,
        &source,
        &destination,
        &destination_expected,
        &staged,
    )?;
    verify_published(&destination, &staged.verification)
        .map_err(|error| preserved_move_error(&source, &destination, &destination, error))?;
    let difference = source_difference(&source, &staged.verification)
        .map_err(|error| preserved_move_error(&source, &destination, &destination, error))?;
    if !difference.is_empty() {
        return Ok(source_retained(
            source.clone(),
            destination,
            source,
            false,
            format!(
                "source changed after staging; no source deletion attempted: {}",
                difference.describe()
            ),
        ));
    }
    recovery::retain_and_delete_source(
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

/// Compares a live tree by content or source identity, including capture-race evidence.
fn difference(
    root: &Path,
    expected: &ContentVerification,
    compare: fn(&ContentVerification, &ContentVerification) -> VerificationDiff,
) -> Result<VerificationDiff, FileOpError> {
    match capture(root) {
        Ok(actual) => Ok(compare(expected, &actual)),
        Err(FileOpError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(expected.missing_tree())
        }
        Err(FileOpError::IdentityChanged(path)) => {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(path.as_path())
                .to_path_buf();
            Ok(VerificationDiff::one_divergent(relative))
        }
        Err(error) => Err(error),
    }
}

/// Returns exact content differences used to gate rollback completion.
pub(super) fn content_difference(
    root: &Path,
    expected: &ContentVerification,
) -> Result<VerificationDiff, FileOpError> {
    difference(root, expected, ContentVerification::compare_content)
}

/// Returns content and native-identity differences used before source deletion.
pub(super) fn source_difference(
    root: &Path,
    expected: &ContentVerification,
) -> Result<VerificationDiff, FileOpError> {
    difference(root, expected, ContentVerification::compare_source)
}

/// Builds the typed both-artifacts-preserved outcome.
pub(super) fn source_retained(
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

/// Recognizes only the host's native cross-volume rename error.
fn is_cross_volume(error: &FileOpError) -> bool {
    let FileOpError::Io { source, .. } = error else {
        return false;
    };
    is_cross_volume_code(source.raw_os_error())
}

/// Windows reports `ERROR_NOT_SAME_DEVICE` as 17.
#[cfg(windows)]
fn is_cross_volume_code(code: Option<i32>) -> bool {
    code == Some(17)
}

/// Unix reports `EXDEV` as 18 on supported targets.
#[cfg(unix)]
fn is_cross_volume_code(code: Option<i32>) -> bool {
    code == Some(18)
}

/// Other targets have no recognized cross-volume rename error.
#[cfg(not(any(windows, unix)))]
fn is_cross_volume_code(_code: Option<i32>) -> bool {
    false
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
