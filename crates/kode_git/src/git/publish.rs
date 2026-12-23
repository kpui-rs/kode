// @author kongweiguang

//! Temporary-index preflight and exclusive atomic publication through Git's index lock.

mod recovery;
mod temp;

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

use super::command::read_optional;
use super::error::GitError;
use super::identity::{GitFileMode, GitObjectId, GitSnapshotIdentity, IndexFingerprint};
use super::index::{IndexEntry, index_entry};
use super::repo::{GitCliRepo, RepoObservation};
use recovery::{resolve_failed_publish, restore_after_verification_failure};
use temp::{
    TempArtifacts, apply_update_to_temp_index, fingerprint_bytes, fingerprint_path, io_error,
    prepare_temp_index,
};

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
    expected_entries: Vec<IndexEntry>,
    expected_fingerprint: IndexFingerprint,
}

/// Builds the temporary index and verifies its target and unrelated entries before locking.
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
    let artifacts = TempArtifacts::new(&repo.index_path)?;
    prepare_temp_index(repo, identity, original_index.as_deref(), &artifacts)?;
    let copied_entries = repo.index_entries(Some(&artifacts.temp_index))?;
    if copied_entries != baseline_entries {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    apply_update_to_temp_index(repo, identity, update, &artifacts.temp_index)?;
    let expected_entries = repo.index_entries(Some(&artifacts.temp_index))?;
    verify_unrelated_entries(&baseline_entries, &expected_entries, identity)?;
    verify_target_entry(
        &expected_entries,
        identity,
        update.object_id.as_ref(),
        update.mode,
    )?;
    let expected_fingerprint = fingerprint_path(repo, &artifacts.temp_index)?;
    Ok(PreparedIndex {
        artifacts,
        original_index,
        expected_entries,
        expected_fingerprint,
    })
}

/// Publishes a prepared index only after locked index, document, and `HEAD` guards pass.
fn publish_locked(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    update: &IndexUpdate,
    prepared: &mut PreparedIndex,
    current_document_revision: impl FnOnce() -> crate::DocumentRevision,
) -> Result<RepoObservation, GitError> {
    let mut lock_file = acquire_index_lock(repo, &mut prepared.artifacts)?;
    let locked_original = validate_locked_snapshot(repo, identity)?;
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
    let before_publish = validate_locked_snapshot(repo, identity)?;
    if before_publish != prepared.original_index {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    write_index_lock(&mut lock_file, &prepared.artifacts.temp_index)?;
    prepared.artifacts.cleanup_temp_files()?;
    drop(lock_file);
    match std::fs::rename(&prepared.artifacts.index_lock, &repo.index_path) {
        Ok(()) => prepared.artifacts.mark_index_lock_published(),
        Err(error) => {
            return Err(resolve_failed_publish(
                repo,
                identity,
                &mut prepared.artifacts,
                &prepared.original_index,
                &prepared.expected_fingerprint,
                error.to_string(),
            ));
        }
    }
    let published = verify_published_index(
        repo,
        identity,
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

/// Acquires the real `<index>.lock` with create-new semantics and owns only that new file.
fn acquire_index_lock(repo: &GitCliRepo, artifacts: &mut TempArtifacts) -> Result<File, GitError> {
    repo.ensure_index_unlocked()?;
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&artifacts.index_lock)
    {
        Ok(file) => {
            artifacts.owns_index_lock = true;
            Ok(file)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(GitError::ActiveIndexLock {
                path: artifacts.index_lock.clone(),
            })
        }
        Err(error) => Err(io_error("create index lock", &artifacts.index_lock, error)),
    }
}

/// Rechecks raw index identity, staged target entry, and `HEAD` while the exclusive lock is held.
fn validate_locked_snapshot(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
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
    let entries = repo.index_entries(None)?;
    verify_target_entry(
        &entries,
        identity,
        identity.staged_blob.as_ref(),
        identity.mode,
    )?;
    Ok(bytes)
}

/// Writes the verified opaque temporary index bytes into the owned lock and flushes them durably.
fn write_index_lock(lock_file: &mut File, temp_index: &Path) -> Result<(), GitError> {
    let bytes = read_optional(temp_index)?.ok_or(GitError::InvalidGitOutput {
        command: "temporary index",
    })?;
    lock_file
        .write_all(&bytes)
        .and_then(|()| lock_file.sync_all())
        .map_err(|error| io_error("flush index lock", temp_index, error))
}

/// Checks the published index fingerprint, target entry, and unrelated entries after replacement.
fn verify_published_index(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    expected_entries: &[IndexEntry],
    expected_fingerprint: &IndexFingerprint,
    update: &IndexUpdate,
) -> Result<(), GitError> {
    if repo.index_fingerprint()? != *expected_fingerprint {
        return Err(GitError::Conflict {
            hunk: identity.hunk_id,
        });
    }
    let entries = repo.index_entries(None)?;
    verify_unrelated_entries(expected_entries, &entries, identity)?;
    verify_target_entry(&entries, identity, update.object_id.as_ref(), update.mode)
}
