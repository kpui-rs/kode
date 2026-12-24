// @author kongweiguang

//! Native rename with case-only temporary staging and explicit rollback state.

use std::io;
use std::path::{Path, PathBuf};

use super::super::identity::{TargetIdentitySnapshot, same_file};
use super::FileOpLifecycle;
use super::publication::publish_no_replace_checked;
use super::types::{FileOpError, FileOperation, RecoveryState, RenameOutcome};

/// Attempts native rename first, then stages only ASCII case-only changes.
pub(super) fn rename(
    lifecycle: &FileOpLifecycle,
    old_relative: &Path,
    new_relative: &Path,
) -> Result<RenameOutcome, FileOpError> {
    let old_path = lifecycle.resolve_mutable(old_relative, false)?;
    let new_path = lifecycle.resolve_mutable(new_relative, false)?;
    ensure_same_parent(&old_path, &new_path)?;
    let old_expected = capture_present(&old_path)?;
    let new_expected = capture(&new_path)?;
    ensure_destination(&old_path, &old_expected, &new_path, &new_expected)?;
    let case_only = is_case_only(old_relative, new_relative);
    match native_rename(
        lifecycle,
        &old_path,
        &new_path,
        &old_expected,
        &new_expected,
    ) {
        Ok(()) => return Ok(RenameOutcome::new(old_path, new_path)),
        Err(error) if !case_only => return Err(error),
        Err(_) => {}
    }
    staged_case_rename(lifecycle, old_path, new_path, old_expected)
}

/// Restricts F2 rename to one parent; cross-directory moves use the move lifecycle.
fn ensure_same_parent(old_path: &Path, new_path: &Path) -> Result<(), FileOpError> {
    if old_path.parent() == new_path.parent() {
        Ok(())
    } else {
        Err(FileOpError::Unsupported(
            "rename requires the same parent; use move_path for directory changes".to_string(),
        ))
    }
}

/// Captures an existing source identity.
pub(super) fn capture_present(path: &Path) -> Result<TargetIdentitySnapshot, FileOpError> {
    let snapshot = capture(path)?;
    if snapshot.exists() {
        Ok(snapshot)
    } else {
        Err(FileOpError::IdentityChanged(path.to_path_buf()))
    }
}

/// Captures present or missing destination evidence.
pub(super) fn capture(path: &Path) -> Result<TargetIdentitySnapshot, FileOpError> {
    TargetIdentitySnapshot::capture(path)
        .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))
}

/// Rejects replacement unless a case-only destination resolves to the same file.
fn ensure_destination(
    old_path: &Path,
    old_expected: &TargetIdentitySnapshot,
    new_path: &Path,
    new_expected: &TargetIdentitySnapshot,
) -> Result<(), FileOpError> {
    let Some(new_identity) = new_expected.identity() else {
        return Ok(());
    };
    let Some(old_identity) = old_expected.identity() else {
        return Err(FileOpError::IdentityChanged(old_path.to_path_buf()));
    };
    if same_file(old_path, old_identity, new_path, new_identity) {
        Ok(())
    } else {
        Err(FileOpError::AlreadyExists(new_path.to_path_buf()))
    }
}

/// Re-verifies both endpoints immediately before one native rename.
pub(super) fn native_rename(
    lifecycle: &FileOpLifecycle,
    from: &Path,
    to: &Path,
    from_expected: &TargetIdentitySnapshot,
    to_expected: &TargetIdentitySnapshot,
) -> Result<(), FileOpError> {
    lifecycle.verify_present(from_expected)?;
    lifecycle.verify_snapshot(to_expected)?;
    rename_unchecked(lifecycle, from, to)?;
    verify_publication(from_expected, to)
}

/// Re-reads a published destination and rejects any identity change during the rename boundary.
fn verify_publication(
    from_expected: &TargetIdentitySnapshot,
    destination: &Path,
) -> Result<(), FileOpError> {
    let published = capture_present(destination)?;
    if published.identity() == from_expected.identity() {
        return Ok(());
    }
    Err(FileOpError::RecoveryRequired(RecoveryState::new(
        FileOperation::Rename,
        vec![
            from_expected.path().to_path_buf(),
            destination.to_path_buf(),
        ],
        "rename published with a different identity; both paths require reconciliation",
    )))
}

/// Invokes the interceptor and native rename without weakening endpoint checks.
pub(super) fn rename_unchecked(
    lifecycle: &FileOpLifecycle,
    from: &Path,
    to: &Path,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_rename(from, to)
        .map_err(|error| FileOpError::io(FileOperation::Rename, from, error))?;
    std::fs::rename(from, to).map_err(|error| FileOpError::io(FileOperation::Rename, from, error))
}

/// Runs the temporary-name state machine after a case-only native rename failure.
fn staged_case_rename(
    lifecycle: &FileOpLifecycle,
    old_path: PathBuf,
    new_path: PathBuf,
    old_expected: TargetIdentitySnapshot,
) -> Result<RenameOutcome, FileOpError> {
    let temporary = lifecycle.temporary_sibling(&old_path, "kode-case")?;
    let temporary_expected = capture(&temporary)?;
    native_rename(
        lifecycle,
        &old_path,
        &temporary,
        &old_expected,
        &temporary_expected,
    )?;
    let staged_expected = capture_present(&temporary)?;
    let destination_expected = capture(&new_path)?;
    let step_two = if destination_expected.exists() {
        Err(FileOpError::AlreadyExists(new_path.clone()))
    } else {
        native_rename(
            lifecycle,
            &temporary,
            &new_path,
            &staged_expected,
            &destination_expected,
        )
    };
    if let Err(error) = step_two {
        return rollback_staged(
            lifecycle,
            old_path,
            new_path,
            temporary,
            &old_expected,
            staged_expected,
            error,
        );
    }
    Ok(RenameOutcome::new(old_path, new_path))
}

/// Restores step one after step two fails, or reports every preserved artifact.
fn rollback_staged(
    lifecycle: &FileOpLifecycle,
    old_path: PathBuf,
    new_path: PathBuf,
    temporary: PathBuf,
    original_expected: &TargetIdentitySnapshot,
    staged_expected: TargetIdentitySnapshot,
    step_two_error: FileOpError,
) -> Result<RenameOutcome, FileOpError> {
    let old_expected = match capture(&old_path) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return Err(rollback_recovery(
                old_path,
                new_path,
                temporary,
                format!("case-only rollback could not verify the original path: {error}"),
            ));
        }
    };
    if old_expected.exists() || staged_expected.identity() != original_expected.identity() {
        return Err(rollback_recovery(
            old_path,
            new_path,
            temporary,
            format!(
                "case-only rollback aborted to avoid overwriting a recreated original or changed staging identity: {step_two_error}"
            ),
        ));
    }
    let rollback = publish_no_replace_checked(
        lifecycle,
        &temporary,
        &old_path,
        &staged_expected,
        &old_expected,
    );
    match rollback {
        Ok(()) => {
            let source = into_io_error(step_two_error, &new_path);
            Err(FileOpError::RenameRolledBack {
                old_path,
                new_path,
                source,
            })
        }
        Err(rollback_error) => Err(FileOpError::RecoveryRequired(RecoveryState::new(
            FileOperation::Rename,
            vec![old_path, new_path, temporary],
            format!("case-only rename and rollback failed: {step_two_error}; {rollback_error}"),
        ))),
    }
}

/// Reports both the recreated original and preserved staging artifact.
fn rollback_recovery(
    old_path: PathBuf,
    new_path: PathBuf,
    temporary: PathBuf,
    message: String,
) -> FileOpError {
    FileOpError::RecoveryRequired(RecoveryState::new(
        FileOperation::Rename,
        vec![old_path.clone(), new_path, temporary.clone()],
        format!(
            "{message}; original={} staged={}",
            old_path.display(),
            temporary.display()
        ),
    ))
}

/// Converts a typed step-two failure to the OS error required by the rollback variant.
fn into_io_error(error: FileOpError, path: &Path) -> io::Error {
    match error {
        FileOpError::Io { source, .. } => source,
        other => io::Error::other(format!("{other} at {}", path.display())),
    }
}

/// Detects ASCII case-only changes while retaining native non-UTF-8 path storage.
fn is_case_only(old_path: &Path, new_path: &Path) -> bool {
    old_path != new_path
        && old_path
            .as_os_str()
            .as_encoded_bytes()
            .eq_ignore_ascii_case(new_path.as_os_str().as_encoded_bytes())
}
