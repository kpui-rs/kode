// @author kongweiguang

//! Recovery handling for failed or ambiguous same-volume index replacement.

use std::fs::OpenOptions;
use std::io::Write;

use super::super::error::GitError;
use super::super::identity::{GitSnapshotIdentity, IndexFingerprint};
use super::super::repo::GitCliRepo;
use super::temp::{TempArtifacts, remove_owned_file};

/// Resolves a failed rename and restores the original index only when the new index is ours.
pub(super) fn resolve_failed_publish(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    artifacts: &mut TempArtifacts,
    original: &Option<Vec<u8>>,
    expected_fingerprint: &IndexFingerprint,
    detail: String,
) -> GitError {
    match repo.index_fingerprint() {
        Ok(actual) if actual == *expected_fingerprint => {
            let restored = restore_original_index(repo, artifacts, original, expected_fingerprint);
            GitError::RecoveryRequired {
                index: repo.index_path.clone(),
                detail: recovery_detail(detail, restored),
            }
        }
        Ok(actual) if actual == identity.index_fingerprint => GitError::RecoveryRequired {
            index: repo.index_path.clone(),
            detail: format!(
                "publish failed before replacement; original index is intact: {detail}"
            ),
        },
        Ok(_) => GitError::RecoveryRequired {
            index: repo.index_path.clone(),
            detail: format!(
                "index changed during an ambiguous publish; left current bytes untouched: {detail}"
            ),
        },
        Err(error) => GitError::RecoveryRequired {
            index: repo.index_path.clone(),
            detail: format!(
                "could not inspect the index after publish failure ({error}): {detail}"
            ),
        },
    }
}

/// Restores the original bytes only if the current index still matches this transaction's output.
pub(super) fn restore_after_verification_failure(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    artifacts: &mut TempArtifacts,
    original: &Option<Vec<u8>>,
    expected_fingerprint: &IndexFingerprint,
    cause: GitError,
) -> GitError {
    match repo.index_fingerprint() {
        Ok(actual) if actual == *expected_fingerprint => {
            let restored = restore_original_index(repo, artifacts, original, expected_fingerprint);
            GitError::RecoveryRequired {
                index: repo.index_path.clone(),
                detail: recovery_detail(cause.to_string(), restored),
            }
        }
        Ok(_) => GitError::Conflict {
            hunk: identity.hunk_id,
        },
        Err(error) => GitError::RecoveryRequired {
            index: repo.index_path.clone(),
            detail: format!("could not verify after publish failure ({error}): {cause}"),
        },
    }
}

/// Atomically restores the saved index bytes under a fresh exclusive lock when safe to do so.
fn restore_original_index(
    repo: &GitCliRepo,
    artifacts: &mut TempArtifacts,
    original: &Option<Vec<u8>>,
    published_fingerprint: &IndexFingerprint,
) -> Result<(), String> {
    let current = repo
        .index_fingerprint()
        .map_err(|error| error.to_string())?;
    if current != *published_fingerprint {
        return Err("current index no longer matches this transaction".to_owned());
    }
    if artifacts.owns_index_lock {
        remove_owned_file(&artifacts.index_lock).map_err(|error| error.to_string())?;
        artifacts.owns_index_lock = false;
    }
    let Some(original) = original else {
        std::fs::remove_file(&repo.index_path).map_err(|error| error.to_string())?;
        return Ok(());
    };
    let mut restore_lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&artifacts.index_lock)
        .map_err(|error| format!("could not acquire recovery lock: {error}"))?;
    artifacts.owns_index_lock = true;
    restore_lock
        .write_all(original)
        .and_then(|()| restore_lock.sync_all())
        .map_err(|error| format!("could not write recovery lock: {error}"))?;
    drop(restore_lock);
    std::fs::rename(&artifacts.index_lock, &repo.index_path)
        .map_err(|error| format!("could not restore original index: {error}"))?;
    artifacts.mark_index_lock_published();
    Ok(())
}

/// Combines the operation error with an explicit indication of whether restoration succeeded.
fn recovery_detail(cause: String, restored: Result<(), String>) -> String {
    match restored {
        Ok(()) => format!("{cause}; original index bytes were restored"),
        Err(error) => format!("{cause}; original index restoration failed: {error}"),
    }
}
