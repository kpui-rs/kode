// @author kongweiguang

//! Recovery handling for failed or ambiguous index replacement with exclusive lock continuity.

use super::super::error::GitError;
use super::super::identity::{GitSnapshotIdentity, IndexFingerprint};
use super::super::repo::GitCliRepo;
use super::ownership::{
    capture_file_identity, handle_matches_identity, read_handle_bytes, sync_parent_dir,
    verify_live_path_identity, verify_owned_handle_path,
};
use super::temp::{TempArtifacts, fingerprint_bytes};

/// Resolves a failed rename, keeping any surviving owned lock live through reconciliation.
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
        Ok(actual) if actual == identity.index_fingerprint => {
            let _ = artifacts.release_owned_index_lock();
            GitError::RecoveryRequired {
                index: repo.index_path.clone(),
                detail: format!(
                    "publish failed before replacement; original index is intact: {detail}"
                ),
            }
        }
        Ok(_) => {
            let _ = artifacts.release_owned_index_lock();
            GitError::RecoveryRequired {
                index: repo.index_path.clone(),
                detail: format!(
                    "index changed during an ambiguous publish; left current bytes untouched: {detail}"
                ),
            }
        }
        Err(error) => {
            let _ = artifacts.release_owned_index_lock();
            GitError::RecoveryRequired {
                index: repo.index_path.clone(),
                detail: format!(
                    "could not inspect the index after publish failure ({error}): {detail}"
                ),
            }
        }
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

/// Restores the original index (or initial absence) while maintaining exclusive lock continuity.
///
/// Re-verifies both the retained recovery lock and the live index physical identity after the
/// Git hashing subprocess returns, aborting before any destructive operation on ownership loss.
pub(in crate::git) fn restore_original_index(
    repo: &GitCliRepo,
    artifacts: &mut TempArtifacts,
    original: &Option<Vec<u8>>,
    published_fingerprint: &IndexFingerprint,
) -> Result<(), String> {
    if artifacts.owns_index_lock {
        artifacts
            .verify_owned_index_lock()
            .map_err(|error| format!("lost recovery lock ownership: {error}"))?;
    } else {
        artifacts
            .acquire_exclusive_index_lock()
            .map_err(|error| format!("could not acquire recovery lock: {error}"))?;
    }

    let result = match original {
        None => remove_published_index_verified(repo, artifacts, published_fingerprint),
        Some(bytes) => {
            restore_published_index_verified(repo, artifacts, bytes, published_fingerprint)
        }
    };
    if result.is_err() && artifacts.owns_index_lock {
        let _ = artifacts.release_owned_index_lock();
    }
    result
}

/// Removes a published index when the original repository had no index file.
fn remove_published_index_verified(
    repo: &GitCliRepo,
    artifacts: &mut TempArtifacts,
    published_fingerprint: &IndexFingerprint,
) -> Result<(), String> {
    #[cfg(windows)]
    let mut target_file = super::ownership::open_for_owned_delete(&repo.index_path)
        .map_err(|error| format!("could not open published index for removal: {error}"))?;
    #[cfg(not(windows))]
    let mut target_file = super::ownership::open_for_verified_read(&repo.index_path)
        .map_err(|error| format!("could not open published index for removal: {error}"))?;

    let target_id = capture_file_identity(&target_file, &repo.index_path)
        .map_err(|error| format!("could not stat published index: {error}"))?;
    let current_bytes = read_handle_bytes(&mut target_file, &repo.index_path)
        .map_err(|error| format!("could not read published index: {error}"))?;
    let current_fp = fingerprint_bytes(repo, Some(&current_bytes))
        .map_err(|error| format!("could not hash published index: {error}"))?;
    if current_fp != *published_fingerprint {
        return Err("current index no longer matches this transaction".to_owned());
    }
    artifacts
        .verify_owned_index_lock()
        .map_err(|error| format!("lost recovery lock ownership before delete: {error}"))?;
    if !verify_owned_handle_path(&target_file, &repo.index_path, &target_id) {
        return Err("published index identity changed during recovery".to_owned());
    }
    #[cfg(unix)]
    if !verify_live_path_identity(&repo.index_path, &target_id) {
        return Err("published index identity changed during recovery".to_owned());
    }
    verify_handle_bytes_unchanged(&mut target_file, &repo.index_path, &current_bytes)?;

    super::ownership::delete_owned_file(&target_file, &repo.index_path, &target_id)
        .map_err(|error| format!("could not remove published index: {error}"))?;
    drop(target_file);
    let _ = sync_parent_dir(&repo.index_path);
    artifacts
        .release_owned_index_lock()
        .map_err(|error| format!("could not release recovery lock: {error}"))?;
    Ok(())
}

/// Restores `original` bytes through the retained lock handle after verifying target identity.
fn restore_published_index_verified(
    repo: &GitCliRepo,
    artifacts: &mut TempArtifacts,
    original: &[u8],
    published_fingerprint: &IndexFingerprint,
) -> Result<(), String> {
    let mut target_file = super::ownership::open_for_verified_read(&repo.index_path)
        .map_err(|error| format!("could not open published index: {error}"))?;
    let target_id = capture_file_identity(&target_file, &repo.index_path)
        .map_err(|error| format!("could not stat published index: {error}"))?;
    let current_bytes = read_handle_bytes(&mut target_file, &repo.index_path)
        .map_err(|error| format!("could not read published index: {error}"))?;
    let current_fp = fingerprint_bytes(repo, Some(&current_bytes))
        .map_err(|error| format!("could not hash published index: {error}"))?;
    if current_fp != *published_fingerprint {
        return Err("current index no longer matches this transaction".to_owned());
    }

    artifacts
        .verify_owned_index_lock()
        .map_err(|error| format!("lost recovery lock ownership before write: {error}"))?;
    artifacts
        .write_index_lock_bytes(original)
        .map_err(|error| format!("could not write recovery lock: {error}"))?;

    artifacts
        .verify_owned_index_lock()
        .map_err(|error| format!("lost recovery lock ownership before restore: {error}"))?;
    if !handle_matches_identity(&target_file, &target_id)
        || !verify_live_path_identity(&repo.index_path, &target_id)
    {
        return Err("published index identity changed during recovery".to_owned());
    }
    verify_handle_bytes_unchanged(&mut target_file, &repo.index_path, &current_bytes)?;
    // On Windows target_file holds FILE_SHARE_READ through hashing and lock preparation above;
    // release it only immediately before handle-bound rename of the retained lock handle.
    drop(target_file);
    artifacts
        .publish_owned_index_lock(&repo.index_path)
        .map_err(|error| format!("could not restore original index: {error}"))?;
    Ok(())
}

/// Re-reads the retained target handle from offset zero to reject in-place rewrites.
pub(in crate::git) fn verify_handle_bytes_unchanged(
    target_file: &mut std::fs::File,
    path: &std::path::Path,
    expected_bytes: &[u8],
) -> Result<(), String> {
    let rechecked = read_handle_bytes(target_file, path)
        .map_err(|error| format!("could not re-read published index: {error}"))?;
    if rechecked != expected_bytes {
        return Err("published index bytes changed in place during recovery".to_owned());
    }
    Ok(())
}

/// Combines the operation error with an explicit indication of whether restoration succeeded.
fn recovery_detail(cause: String, restored: Result<(), String>) -> String {
    match restored {
        Ok(()) => format!("{cause}; original index bytes were restored"),
        Err(error) => format!("{cause}; original index restoration failed: {error}"),
    }
}
