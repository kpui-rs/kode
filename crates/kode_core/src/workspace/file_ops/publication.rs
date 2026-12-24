// @author kongweiguang

//! No-replace publication for staged files, links, and recovery-sensitive directories.

use std::io;
use std::path::Path;

use super::super::identity::{FileIdentity, FileKind, TargetIdentitySnapshot};
use super::FileOpLifecycle;
use super::types::{FileOpError, FileOperation, RecoveryState};

/// Distinguishes a preserved staging artifact from an uncertain publication result.
#[derive(Debug)]
pub(super) enum PublicationError {
    /// The operation did not remove staging; any target occupant was not replaced by this call.
    Preserved(io::Error),
    /// Publication may have occurred, so both paths require explicit reconciliation.
    Uncertain(io::Error),
}

/// Re-verifies both endpoints and publishes through the shared no-replace primitive.
pub(super) fn publish_no_replace_checked(
    lifecycle: &FileOpLifecycle,
    staging: &Path,
    target: &Path,
    staging_expected: &TargetIdentitySnapshot,
    target_expected: &TargetIdentitySnapshot,
) -> Result<(), FileOpError> {
    lifecycle.verify_present(staging_expected)?;
    lifecycle.verify_snapshot(target_expected)?;
    if target_expected.exists() {
        return Err(FileOpError::AlreadyExists(target.to_path_buf()));
    }
    lifecycle
        .interceptor
        .before_rename(staging, target)
        .map_err(|error| FileOpError::io(FileOperation::Rename, staging, error))?;
    lifecycle.verify_present(staging_expected)?;
    publish_no_replace(staging, target).map_err(|error| into_file_error(error, staging, target))?;
    verify_publication(staging_expected, target)
}

/// Publishes without replacing a target, using atomic hard links for non-directories.
///
/// A successful hard link is verified against the original staging metadata before the
/// staging name is removed. Every hard-link failure returns with staging untouched.
pub(super) fn publish_no_replace(staging: &Path, target: &Path) -> Result<(), PublicationError> {
    let expected = FileIdentity::capture(staging).map_err(PublicationError::Preserved)?;
    if expected.kind() == FileKind::Directory {
        publish_directory(staging, target, &expected)
    } else {
        publish_non_directory(staging, target, &expected)
    }
}

/// Uses the kernel's atomic no-replace hard-link operation and then removes staging.
fn publish_non_directory(
    staging: &Path,
    target: &Path,
    expected: &FileIdentity,
) -> Result<(), PublicationError> {
    std::fs::hard_link(staging, target).map_err(PublicationError::Preserved)?;
    let current_staging = FileIdentity::capture(staging).map_err(PublicationError::Uncertain)?;
    let published = FileIdentity::capture(target).map_err(PublicationError::Uncertain)?;
    if &current_staging != expected || &published != expected {
        return Err(PublicationError::Uncertain(io::Error::other(
            "hard-link publication identity changed before staging removal",
        )));
    }
    std::fs::remove_file(staging).map_err(PublicationError::Uncertain)
}

/// Uses a checked rename only where safe `std` provides no atomic no-replace directory link.
///
/// The target is checked with `symlink_metadata` immediately before renaming, after the
/// interceptor boundary. Unix can still replace an empty directory substituted after that
/// check, while non-empty targets fail with `ENOTEMPTY` or `EEXIST`; pure safe `std` cannot
/// close that remaining directory race. Detected occupants preserve staging and return a
/// conflict, and an uncertain rename result requires explicit recovery.
fn publish_directory(
    staging: &Path,
    target: &Path,
    expected: &FileIdentity,
) -> Result<(), PublicationError> {
    match std::fs::symlink_metadata(target) {
        Ok(_) => {
            return Err(PublicationError::Preserved(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "directory publication target appeared before rename",
            )));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(PublicationError::Preserved(error)),
    }
    std::fs::rename(staging, target).map_err(|error| {
        if std::fs::symlink_metadata(staging).is_ok() {
            PublicationError::Preserved(error)
        } else {
            PublicationError::Uncertain(error)
        }
    })?;
    let published = FileIdentity::capture(target).map_err(PublicationError::Uncertain)?;
    if &published != expected {
        return Err(PublicationError::Uncertain(io::Error::other(
            "directory publication identity changed during rename",
        )));
    }
    Ok(())
}

/// Converts publication failure into a conflict or an explicit two-path recovery state.
fn into_file_error(error: PublicationError, staging: &Path, target: &Path) -> FileOpError {
    match error {
        PublicationError::Preserved(source) if source.kind() == io::ErrorKind::AlreadyExists => {
            FileOpError::AlreadyExists(target.to_path_buf())
        }
        PublicationError::Preserved(source) => {
            FileOpError::io(FileOperation::Rename, target, source)
        }
        PublicationError::Uncertain(source) => FileOpError::RecoveryRequired(RecoveryState::new(
            FileOperation::Rename,
            vec![staging.to_path_buf(), target.to_path_buf()],
            format!(
                "no-replace publication has an uncertain result; reconcile both paths before retrying: {source}"
            ),
        )),
    }
}

/// Re-reads the published target and requires the exact staged identity.
fn verify_publication(expected: &TargetIdentitySnapshot, target: &Path) -> Result<(), FileOpError> {
    let published = TargetIdentitySnapshot::capture(target)
        .map_err(|error| FileOpError::io(FileOperation::Identity, target, error))?;
    if published.exists() && published.identity() == expected.identity() {
        return Ok(());
    }
    Err(FileOpError::RecoveryRequired(RecoveryState::new(
        FileOperation::Rename,
        vec![expected.path().to_path_buf(), target.to_path_buf()],
        "no-replace publication verification found a different identity; both paths require reconciliation",
    )))
}
