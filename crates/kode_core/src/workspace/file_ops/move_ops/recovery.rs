// @author kongweiguang

//! Source retention and manifest-gated rollback for cross-volume moves.

use std::path::{Path, PathBuf};

use super::super::super::identity::TargetIdentitySnapshot;
use super::super::FileOpLifecycle;
use super::super::delete::remove_verified_tree;
use super::super::digest::{ContentVerification, VerificationDiff};
use super::super::outcomes::{MoveCompletion, MoveOutcome};
use super::super::publication::publish_no_replace_checked;
use super::super::rename::{capture as capture_snapshot, capture_present, native_rename};
use super::super::transfer::{capture_missing, publish_staged, stage_copy, verify_published};
use super::super::types::FileOpError;
use super::{content_difference, source_difference, source_retained};

/// Owns every artifact and the original manifest throughout one recovery attempt.
#[derive(Debug)]
struct RecoveryContext {
    source: PathBuf,
    destination: PathBuf,
    retention: PathBuf,
    verification: ContentVerification,
}

/// Stages source deletion under a temporary name so ordinary failures can roll back.
pub(super) fn retain_and_delete_source(
    lifecycle: &FileOpLifecycle,
    source: PathBuf,
    destination: PathBuf,
    source_expected: TargetIdentitySnapshot,
    verification: ContentVerification,
) -> Result<MoveOutcome, FileOpError> {
    let retention = lifecycle.temporary_sibling(&source, "kode-source")?;
    let retention_expected = capture_missing(&retention)?;
    let context = RecoveryContext {
        source,
        destination,
        retention,
        verification,
    };
    if let Err(error) = native_rename(
        lifecycle,
        &context.source,
        &context.retention,
        &source_expected,
        &retention_expected,
    ) {
        return Ok(retention_rename_failed(&context, error));
    }
    delete_retained_source(lifecycle, &context)
}

/// Reports actual artifact locations after an uncertain retention rename.
fn retention_rename_failed(context: &RecoveryContext, error: FileOpError) -> MoveOutcome {
    let source_exists = present(&context.source);
    let retention_exists = present(&context.retention);
    match (source_exists, retention_exists) {
        (true, false) => verified_source_outcome(context, error, VerificationDiff::default()),
        (true, true) => retained(
            context,
            &context.source,
            false,
            format!(
                "RECOVERY REQUIRED: both source names exist after {error}; retention was {:?}",
                context.retention
            ),
        ),
        (false, true) => retained(
            context,
            &context.retention,
            false,
            format!("RECOVERY REQUIRED: source exists only at the retention path after {error}"),
        ),
        (false, false) => retained(
            context,
            &context.retention,
            false,
            format!("RECOVERY REQUIRED: neither source name could be verified after {error}"),
        ),
    }
}

/// Re-verifies the complete retained tree before starting manifest-guided removal.
fn delete_retained_source(
    lifecycle: &FileOpLifecycle,
    context: &RecoveryContext,
) -> Result<MoveOutcome, FileOpError> {
    match source_difference(&context.retention, &context.verification) {
        Ok(difference) if !difference.is_empty() => {
            let error = FileOpError::IdentityChanged(context.retention.clone());
            return Ok(restore_retained_name(lifecycle, context, error, difference));
        }
        Ok(_) => {}
        Err(error) => return Ok(rollback_retained(lifecycle, context, error)),
    }
    match remove_verified_tree(lifecycle, &context.retention, &context.verification) {
        Ok(()) => Ok(completed_move(context)),
        Err(error) if matches!(&error, FileOpError::IdentityChanged(_)) => {
            let difference = source_difference(&context.retention, &context.verification)
                .unwrap_or_else(|_| VerificationDiff::one_divergent(PathBuf::new()));
            Ok(restore_retained_name(lifecycle, context, error, difference))
        }
        Err(error) => Ok(rollback_retained(lifecycle, context, error)),
    }
}

/// Requires the original source name to remain absent after retained cleanup.
fn completed_move(context: &RecoveryContext) -> MoveOutcome {
    match capture_snapshot(&context.source) {
        Ok(snapshot) if !snapshot.exists() => MoveOutcome::Completed(MoveCompletion::new(
            context.source.clone(),
            context.destination.clone(),
            true,
        )),
        Ok(_) => {
            let difference = content_difference(&context.source, &context.verification)
                .unwrap_or_else(|_| VerificationDiff::one_divergent(PathBuf::new()));
            retained(
                context,
                &context.source,
                false,
                format!(
                    "RECOVERY REQUIRED: source path was recreated during move; occupant preserved: {}",
                    difference.describe()
                ),
            )
        }
        Err(error) => retained(
            context,
            &context.source,
            false,
            format!("RECOVERY REQUIRED: final source-absence check failed: {error}"),
        ),
    }
}

/// Rolls back ordinary deletion failures without ever overwriting divergent content.
fn rollback_retained(
    lifecycle: &FileOpLifecycle,
    context: &RecoveryContext,
    delete_error: FileOpError,
) -> MoveOutcome {
    let difference = match content_difference(&context.retention, &context.verification) {
        Ok(difference) => difference,
        Err(error) => {
            return retained(
                context,
                &context.retention,
                false,
                format!(
                    "RECOVERY REQUIRED: {delete_error}; retention verification failed: {error}"
                ),
            );
        }
    };
    if difference.has_divergent_entries() {
        return restore_retained_name(lifecycle, context, delete_error, difference);
    }
    if !difference.is_empty() {
        return restore_source_from_destination(lifecycle, context, delete_error, difference);
    }
    restore_retained_name(lifecycle, context, delete_error, difference)
}

/// Restores only the retained name and verifies the resulting tree before reporting success.
fn restore_retained_name(
    lifecycle: &FileOpLifecycle,
    context: &RecoveryContext,
    delete_error: FileOpError,
    previous: VerificationDiff,
) -> MoveOutcome {
    let source_expected = match capture_missing(&context.source) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return retained(
                context,
                &context.source,
                false,
                format!(
                    "RECOVERY REQUIRED: {delete_error}; source path became occupied: {error}; {}",
                    previous.describe()
                ),
            );
        }
    };
    let retention_expected = match capture_present(&context.retention) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return retained(
                context,
                &context.retention,
                false,
                format!(
                    "RECOVERY REQUIRED: {delete_error}; retained source missing: {error}; {}",
                    previous.describe()
                ),
            );
        }
    };
    if let Err(error) = publish_no_replace_checked(
        lifecycle,
        &context.retention,
        &context.source,
        &retention_expected,
        &source_expected,
    ) {
        return retained(
            context,
            &context.retention,
            false,
            format!(
                "RECOVERY REQUIRED: {delete_error}; rollback failed: {error}; {}",
                previous.describe()
            ),
        );
    }
    verified_source_outcome(context, delete_error, previous)
}

/// Restores missing-only partial deletion from the verified published destination.
fn restore_source_from_destination(
    lifecycle: &FileOpLifecycle,
    context: &RecoveryContext,
    delete_error: FileOpError,
    previous: VerificationDiff,
) -> MoveOutcome {
    if let Err(error) = verify_published(&context.destination, &context.verification) {
        return retained(
            context,
            &context.retention,
            false,
            format!(
                "RECOVERY REQUIRED: destination changed before source restore: {error}; {}",
                previous.describe()
            ),
        );
    }
    let staged = match stage_copy(
        lifecycle,
        &context.destination,
        &context.source,
        "kode-source-restore",
    ) {
        Ok(staged) => staged,
        Err(error) => {
            return retained(
                context,
                &context.retention,
                false,
                format!(
                    "RECOVERY REQUIRED: source restore failed: {delete_error}; {error}; previous {}",
                    previous.describe()
                ),
            );
        }
    };
    let source_expected = match capture_missing(&context.source) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return retained(
                context,
                &context.source,
                false,
                format!(
                    "RECOVERY REQUIRED: source path changed during restore: {error}; staging was {:?}; previous {}",
                    staged.temporary,
                    previous.describe()
                ),
            );
        }
    };
    if let Err(error) = publish_staged(
        lifecycle,
        &staged.temporary,
        &context.source,
        &staged.temporary_expected,
        &source_expected,
    ) {
        return retained(
            context,
            &context.retention,
            false,
            format!(
                "RECOVERY REQUIRED: source restore publication failed: {error}; staging was {:?}; previous {}",
                staged.temporary,
                previous.describe()
            ),
        );
    }
    verified_source_outcome(context, delete_error, previous)
}

/// Reports rollback success only after exact paths, counts, and content digests match.
fn verified_source_outcome(
    context: &RecoveryContext,
    delete_error: FileOpError,
    previous: VerificationDiff,
) -> MoveOutcome {
    match content_difference(&context.source, &context.verification) {
        Ok(current) => {
            let completed = current.is_empty();
            retained(
                context,
                &context.source,
                completed,
                format!(
                    "source recovery after {delete_error}; previous {}; current {}; {}",
                    previous.describe(),
                    current.describe(),
                    retention_state(context)
                ),
            )
        }
        Err(error) => retained(
            context,
            &context.source,
            false,
            format!(
                "RECOVERY REQUIRED: restored source verification failed: {error}; previous {}; {}",
                previous.describe(),
                retention_state(context)
            ),
        ),
    }
}

/// Builds an outcome while preserving the requested and actual artifact paths.
fn retained(
    context: &RecoveryContext,
    retained_path: &Path,
    rollback_completed: bool,
    message: String,
) -> MoveOutcome {
    source_retained(
        context.source.clone(),
        context.destination.clone(),
        retained_path.to_path_buf(),
        rollback_completed,
        message,
    )
}

/// Describes any partial retention artifact left after destination restoration.
fn retention_state(context: &RecoveryContext) -> String {
    if present(&context.retention) {
        format!("partial retention preserved at {:?}", context.retention)
    } else {
        "no retention artifact remains".to_string()
    }
}

/// Uses metadata only for artifact reporting, never as manifest verification.
fn present(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}
