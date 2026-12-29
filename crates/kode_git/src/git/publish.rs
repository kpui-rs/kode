// @author kongweiguang

//! Temporary-index preflight and exclusive atomic publication through Git's index lock.

mod ownership;
mod recovery;
mod temp;

#[cfg(test)]
pub(in crate::git) use ownership::physical_identity_of_path;
#[cfg(test)]
pub(in crate::git) use recovery::{restore_original_index, verify_handle_bytes_unchanged};
#[cfg(test)]
pub(in crate::git) use temp::{TempArtifacts, fingerprint_bytes};

use super::command::read_optional;
use super::error::GitError;
use super::identity::{GitFileMode, GitObjectId, GitSnapshotIdentity, IndexFingerprint};
use super::index::{IndexEntry, index_entry};
use super::repo::{GitCliRepo, RepoObservation};
use ownership::{read_file_and_identity, read_file_and_identity_retained, same_physical_identity};
use recovery::{resolve_failed_publish, restore_after_verification_failure};
#[cfg(not(test))]
use temp::{TempArtifacts, fingerprint_bytes};
use temp::{apply_update_to_temp_index, prepare_temp_index};

/// The entry to publish into the preflight index, or `None` for a staged deletion.
#[derive(Clone, Debug)]
pub(super) struct IndexUpdate {
    pub(super) object_id: Option<GitObjectId>,
    pub(super) mode: Option<GitFileMode>,
}

/// Creates, validates, exclusively locks, and publishes one prepared index update.
pub(super) fn publish_index_update(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    update: &IndexUpdate,
    current_document_revision: impl FnOnce() -> crate::DocumentRevision,
    before_lock_hook: impl FnOnce() -> Result<(), GitError>,
) -> Result<RepoObservation, GitError> {
    let mut prepared = prepare_preflight(repo, identity, update)?;
    before_lock_hook()?;
    publish_locked(
        repo,
        identity,
        update,
        &mut prepared,
        current_document_revision,
    )
}

struct PreparedIndex {
    artifacts: TempArtifacts,
    original_index: Option<Vec<u8>>,
    baseline_entries: Vec<IndexEntry>,
    verified_bytes: Vec<u8>,
    expected_entries: Vec<IndexEntry>,
    expected_fingerprint: IndexFingerprint,
}

/// Builds the temporary index and captures verified bytes once before acquiring the real lock.
fn prepare_preflight(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    update: &IndexUpdate,
) -> Result<PreparedIndex, GitError> {
    validate_snapshot_before_preflight(repo, identity)?;
    let original_index = read_optional(&repo.index_path)?;
    if fingerprint_bytes(repo, original_index.as_deref())? != identity.index_fingerprint {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    let baseline_entries = repo.index_entries(None)?;
    verify_target_entry(
        &baseline_entries,
        identity,
        identity.staged_blob.as_ref(),
        identity.mode,
    )?;
    let mut artifacts = TempArtifacts::new(&repo.index_path)?;
    prepare_temp_index(repo, identity, original_index.as_deref(), &mut artifacts)?;
    if let Some(orig) = original_index.as_deref() {
        let (copied_bytes, _) =
            read_file_and_identity(&artifacts.temp_index)?.ok_or(GitError::Conflict {
                hunk: identity.hunk_id,
            })?;
        if copied_bytes.as_slice() != orig {
            return Err(GitError::Conflict {
                hunk: identity.hunk_id,
            });
        }
    } else {
        let copied_entries = repo.index_entries(Some(&artifacts.temp_index))?;
        if copied_entries != baseline_entries {
            return Err(GitError::Conflict {
                hunk: identity.hunk_id,
            });
        }
    }
    apply_update_to_temp_index(repo, identity, update, &mut artifacts)?;

    // Capture verified temp-index bytes once and confirm identity and bytes stayed stable
    // across Git's listing check so publication never re-reads an unverified path.
    let (verified_bytes, temp_id) =
        read_file_and_identity(&artifacts.temp_index)?.ok_or(GitError::InvalidGitOutput {
            command: "temporary index",
        })?;
    let expected_fingerprint = fingerprint_bytes(repo, Some(&verified_bytes))?;
    let expected_entries = repo.index_entries(Some(&artifacts.temp_index))?;
    let (after_file, after_bytes, after_id) =
        read_file_and_identity_retained(&artifacts.temp_index)?.ok_or(GitError::Conflict {
            hunk: identity.hunk_id,
        })?;
    if !same_physical_identity(&after_id, &temp_id) || after_bytes != verified_bytes {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    artifacts.record_verified_temp_index(after_file, temp_id);
    verify_unrelated_entries(&baseline_entries, &expected_entries, identity)?;
    verify_target_entry(
        &expected_entries,
        identity,
        update.object_id.as_ref(),
        update.mode,
    )?;
    Ok(PreparedIndex {
        artifacts,
        original_index,
        baseline_entries,
        verified_bytes,
        expected_entries,
        expected_fingerprint,
    })
}

/// Publishes the exact verified bytes only after locked index, document, and `HEAD` guards pass.
fn publish_locked(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    update: &IndexUpdate,
    prepared: &mut PreparedIndex,
    current_document_revision: impl FnOnce() -> crate::DocumentRevision,
) -> Result<RepoObservation, GitError> {
    repo.ensure_index_unlocked()?;
    prepared.artifacts.acquire_exclusive_index_lock()?;
    let locked_head_raw = repo.head_raw_snapshot();
    let locked_original = validate_locked_snapshot(
        repo,
        identity,
        Some((&prepared.original_index, &prepared.baseline_entries)),
    )?;
    if locked_original != prepared.original_index {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    let actual_document_revision = current_document_revision();
    if actual_document_revision != identity.document_revision {
        return Err(GitError::StaleDocumentRevision {
            expected: identity.document_revision,
            actual: actual_document_revision,
        });
    }
    // Skip re-running `git status` + `ls-files` when neither raw index nor loose HEAD moved
    // during `current_document_revision()`.
    let raw_unchanged = locked_head_raw.is_some()
        && locked_head_raw == repo.head_raw_snapshot()
        && read_optional(&repo.index_path)? == locked_original;
    if !raw_unchanged {
        let before_publish = validate_locked_snapshot(repo, identity, None)?;
        if before_publish != prepared.original_index {
            return Err(GitError::Conflict {
                hunk: identity.hunk_id,
            });
        }
    }
    if fingerprint_bytes(repo, Some(&prepared.verified_bytes))? != prepared.expected_fingerprint {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    prepared
        .artifacts
        .write_index_lock_bytes(&prepared.verified_bytes)?;
    prepared.artifacts.cleanup_temp_files()?;
    if let Err(error) = prepared
        .artifacts
        .publish_owned_index_lock(&repo.index_path)
    {
        return Err(resolve_failed_publish(
            repo,
            identity,
            &mut prepared.artifacts,
            &prepared.original_index,
            &prepared.expected_fingerprint,
            error.to_string(),
        ));
    }
    verify_and_observe_published(repo, identity, update, prepared)
}

/// Verifies published index bytes and returns the matching post-publish observation or recovers.
fn verify_and_observe_published(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    update: &IndexUpdate,
    prepared: &mut PreparedIndex,
) -> Result<RepoObservation, GitError> {
    let published = verify_published_index(
        repo,
        identity,
        &prepared.verified_bytes,
        &prepared.expected_entries,
        &prepared.expected_fingerprint,
        update,
    );
    if let Err(error) = published {
        return Err(restore_after_verification_failure(
            repo,
            identity,
            &mut prepared.artifacts,
            &prepared.original_index,
            &prepared.expected_fingerprint,
            error,
        ));
    }
    let observation = match repo.observe(true) {
        Ok(observation) => observation,
        Err(error) => {
            return Err(restore_after_verification_failure(
                repo,
                identity,
                &mut prepared.artifacts,
                &prepared.original_index,
                &prepared.expected_fingerprint,
                error,
            ));
        }
    };
    if !matches_published_observation(&observation, identity, &prepared.expected_fingerprint) {
        return Err(restore_after_verification_failure(
            repo,
            identity,
            &mut prepared.artifacts,
            &prepared.original_index,
            &prepared.expected_fingerprint,
            GitError::Conflict {
                hunk: identity.hunk_id,
            },
        ));
    }
    Ok(observation)
}

/// Keeps the final index and `HEAD` guards together before the published snapshot is accepted.
fn matches_published_observation(
    observation: &RepoObservation,
    identity: &GitSnapshotIdentity,
    expected_fingerprint: &IndexFingerprint,
) -> bool {
    observation.index_fingerprint == *expected_fingerprint
        && observation.head_oid == identity.head_oid
}

/// Checks the optimistic repository identity before spending time on temporary-index work.
fn validate_snapshot_before_preflight(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
) -> Result<(), GitError> {
    let observation = repo.observe(false)?;
    if observation.revision != identity.repository_revision {
        return Err(GitError::StaleRepositoryRevision {
            expected: identity.repository_revision,
            actual: observation.revision,
        });
    }
    if observation.index_fingerprint != identity.index_fingerprint
        || observation.head_oid != identity.head_oid
        || observation.state_fingerprint != identity.state_fingerprint
    {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    Ok(())
}

/// Confirms every non-target staged entry remained identical across Git's temporary-index update.
fn verify_unrelated_entries(
    before: &[IndexEntry],
    after: &[IndexEntry],
    identity: &GitSnapshotIdentity,
) -> Result<(), GitError> {
    let before_unrelated: Vec<_> = before
        .iter()
        .filter(|entry| entry.path.as_slice() != identity.path.as_bytes())
        .collect();
    let after_unrelated: Vec<_> = after
        .iter()
        .filter(|entry| entry.path.as_slice() != identity.path.as_bytes())
        .collect();
    if before_unrelated != after_unrelated {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    Ok(())
}

/// Verifies the target entry's staged OID, mode, and merge stage through Git's own listing.
fn verify_target_entry(
    entries: &[IndexEntry],
    identity: &GitSnapshotIdentity,
    object_id: Option<&GitObjectId>,
    mode: Option<GitFileMode>,
) -> Result<(), GitError> {
    if entries
        .iter()
        .any(|entry| entry.path.as_slice() == identity.path.as_bytes() && entry.stage != 0)
    {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    match (index_entry(entries, &identity.path), object_id, mode) {
        (None, None, None) => Ok(()),
        (Some(entry), Some(object_id), Some(mode))
            if entry.object_id == *object_id && entry.mode == mode.raw() && entry.stage == 0 =>
        {
            Ok(())
        }
        _ => Err(GitError::Conflict {
            hunk: identity.hunk_id,
        }),
    }
}

/// Rechecks raw index identity, staged target entry, and `HEAD` while the exclusive lock is held.
fn validate_locked_snapshot(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    cached_baseline: Option<(&Option<Vec<u8>>, &[IndexEntry])>,
) -> Result<Option<Vec<u8>>, GitError> {
    let observation = repo.observe(true)?;
    if observation.index_fingerprint != identity.index_fingerprint
        || observation.head_oid != identity.head_oid
        || observation.state_fingerprint != identity.state_fingerprint
    {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    let bytes = read_optional(&repo.index_path)?;
    // Skip re-spawning `git ls-files` when raw index bytes match the verified preflight baseline.
    let reusable = cached_baseline.and_then(|(expected_bytes, entries)| {
        (&bytes == expected_bytes).then_some(entries)
    });
    if let Some(entries) = reusable {
        verify_target_entry(entries, identity, identity.staged_blob.as_ref(), identity.mode)?;
    } else {
        let entries = repo.index_entries(None)?;
        verify_target_entry(&entries, identity, identity.staged_blob.as_ref(), identity.mode)?;
    }
    Ok(bytes)
}

/// Checks the published index fingerprint, target entry, and unrelated entries after replacement.
fn verify_published_index(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    verified_bytes: &[u8],
    expected_entries: &[IndexEntry],
    expected_fingerprint: &IndexFingerprint,
    update: &IndexUpdate,
) -> Result<(), GitError> {
    let published_bytes = read_optional(&repo.index_path)?;
    let published_fp = fingerprint_bytes(repo, published_bytes.as_deref())?;
    if published_fp != *expected_fingerprint {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    // Skip re-spawning `git ls-files` when published bytes match the preflight verified index.
    if published_bytes.as_deref() == Some(verified_bytes) {
        return verify_target_entry(
            expected_entries,
            identity,
            update.object_id.as_ref(),
            update.mode,
        );
    }
    let entries = repo.index_entries(None)?;
    verify_unrelated_entries(expected_entries, &entries, identity)?;
    verify_target_entry(&entries, identity, update.object_id.as_ref(), update.mode)
}
