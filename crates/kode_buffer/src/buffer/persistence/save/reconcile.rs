// @author kongweiguang
#![deny(unsafe_code)]

//! Owner-thread save reconciliation, direct savepoint pinning, and remap retry.

use std::fs;

use crate::buffer::SavePhase;
use crate::buffer::persistence::manifest::ContentDigest;
use crate::buffer::persistence::stream::CleanupPolicy;
use crate::{BufferError, SaveOutcome, TextBuffer};

use super::super::journal;
use super::{SaveCompletion, table_from_saved_file};

/// Reconciles a committed snapshot without clearing edits made after its pinned revision.
pub(crate) fn reconcile_save(
    buffer: &mut TextBuffer,
    completion: SaveCompletion,
) -> Result<SaveOutcome, BufferError> {
    if let Some(outcome) = validate_completion(buffer, &completion)? {
        return Ok(outcome);
    }
    reconcile_valid(buffer, completion)
}

fn reconcile_valid(
    buffer: &mut TextBuffer,
    completion: SaveCompletion,
) -> Result<SaveOutcome, BufferError> {
    if !digest_still_matches(&completion) {
        return Ok(recovery_required(buffer, &completion));
    }
    buffer.save_phase = SavePhase::Reconciling;
    adopt_committed_metadata(buffer, &completion);
    // The completion carries the exact pinned state; no revision timeline is needed.
    buffer.mark_saved_with_metadata(
        completion.saved_history_state,
        completion.metadata.persistent_snapshot(),
    );
    completion.release_inflight();
    if matches!(
        &completion.outcome,
        SaveOutcome::CommittedDurabilityUncertain { .. }
    ) {
        return Ok(durability_uncertain(buffer, &completion));
    }
    if buffer.revision != completion.revision {
        return rebase_concurrent_edits(buffer, &completion);
    }
    if completion.phase == SavePhase::RemapPending {
        return Ok(remap_pending(buffer, &completion));
    }
    adopt_saved_root(buffer, &completion)
}

/// Returns whether every ownership component of a completion matches this buffer.
fn completion_owned(buffer: &TextBuffer, completion: &SaveCompletion) -> bool {
    if completion.id != buffer.id
        || buffer.save_operation != Some(completion.operation)
        || (completion.source_generation != buffer.source_generation
            && completion.next_source_generation != buffer.source_generation)
        || buffer.metadata.path.as_deref() != Some(completion.target.as_path())
    {
        return false;
    }
    buffer
        .recovery_stream
        .as_ref()
        .is_none_or(|stream| stream.recovery_id() == completion.recovery_id)
}

/// Rejects stale completions and returns any outcome that needs no further reconciliation.
fn validate_completion(
    buffer: &mut TextBuffer,
    completion: &SaveCompletion,
) -> Result<Option<SaveOutcome>, BufferError> {
    if !completion_owned(buffer, completion) {
        return Err(BufferError::CompletionIdentityMismatch);
    }
    if let SaveOutcome::Aborted { phase, error } = &completion.outcome {
        completion.release_inflight();
        buffer.save_phase = *phase;
        buffer.pending_completion = None;
        buffer.save_operation = None;
        buffer
            .save_active
            .store(false, std::sync::atomic::Ordering::Release);
        if *error == BufferError::CheckpointDegraded {
            buffer.checkpoint_degraded = true;
        }
        return Ok(Some(completion.outcome.clone()));
    }
    if matches!(&completion.outcome, SaveOutcome::RecoveryRequired { .. }) {
        return Ok(Some(recovery_required(buffer, completion)));
    }
    if buffer.revision < completion.revision
        || buffer
            .recovery_stream
            .as_ref()
            .is_some_and(|stream| stream.recovery_id() != completion.recovery_id)
    {
        return Ok(Some(recovery_required(buffer, completion)));
    }
    Ok(None)
}

fn digest_still_matches(completion: &SaveCompletion) -> bool {
    match (completion.published_digest, completion.fingerprint) {
        (Some(expected), Some(_)) => {
            super::file_hash(&completion.target).is_some_and(|actual| actual == expected)
        }
        _ => true,
    }
}

/// Records the newly published file baseline without changing the current document revision.
fn adopt_committed_metadata(buffer: &mut TextBuffer, completion: &SaveCompletion) {
    buffer.source_generation = completion.next_source_generation;
    buffer.saved_revision = completion.revision;
    if completion.fingerprint.is_some() {
        buffer.external_fingerprint = completion.fingerprint;
    }
    buffer.metadata.original_len =
        fs::metadata(&completion.target).map_or(buffer.table.len(), |item| item.len());
}

/// Retains newer edits while adopting the already rotated recovery generation.
fn rebase_concurrent_edits(
    buffer: &mut TextBuffer,
    completion: &SaveCompletion,
) -> Result<SaveOutcome, BufferError> {
    if completion.rotation.is_none() && completion.recovery.is_none() {
        if journal::rewrite_checkpoint_table_for_save(
            &completion.target,
            buffer.id,
            completion.fingerprint,
            buffer.revision,
            &buffer.table,
        )
        .is_err()
        {
            return Ok(recovery_required(buffer, completion));
        }
        buffer.durable_revision = buffer.revision;
    }
    if buffer.queued_revision < buffer.revision {
        buffer.queued_revision = buffer.revision;
    }
    let durable = buffer.durable_revision();
    if buffer.durable_revision < durable {
        buffer.durable_revision = durable;
    }
    if completion.phase == SavePhase::RemapPending {
        return Ok(remap_pending(buffer, completion));
    }
    buffer.remap_pending = false;
    buffer.pending_completion = None;
    buffer.save_operation = None;
    buffer
        .save_active
        .store(false, std::sync::atomic::Ordering::Release);
    buffer.save_phase = SavePhase::Idle;
    buffer.refresh_dirty();
    Ok(SaveOutcome::Committed {
        revision: completion.revision,
    })
}

/// Adopts the verified saved root and leaves generation cleanup to the publication receipt.
fn adopt_saved_root(
    buffer: &mut TextBuffer,
    completion: &SaveCompletion,
) -> Result<SaveOutcome, BufferError> {
    buffer.save_phase = SavePhase::Adopting;
    let adopted = table_from_saved_file(
        &completion.target,
        completion.metadata.encoding,
        completion.metadata.has_bom,
        completion.metadata.strategy,
        completion.metadata.source_policy,
    );
    let Ok((table, fingerprint, source_policy)) = adopted else {
        return Ok(remap_pending(buffer, completion));
    };
    if completion
        .fingerprint
        .is_some_and(|expected| expected != fingerprint)
    {
        return Ok(recovery_required(buffer, completion));
    }
    if completion.recovery.is_none() && journal::clear_wal(&completion.target, buffer.id).is_err() {
        return Ok(remap_pending(buffer, completion));
    }
    buffer.table = table;
    buffer.external_fingerprint = Some(fingerprint);
    buffer.backing_path = None;
    buffer.backing_fingerprint = None;
    buffer.metadata.source_policy = source_policy;
    if buffer.queued_revision < completion.revision {
        buffer.queued_revision = completion.revision;
    }
    if buffer.durable_revision < completion.revision {
        buffer.durable_revision = completion.revision;
    }
    buffer.mark_saved_with_metadata(
        completion.saved_history_state,
        completion.metadata.persistent_snapshot(),
    );
    buffer.remap_pending = false;
    buffer.pending_completion = None;
    buffer.save_operation = None;
    buffer
        .save_active
        .store(false, std::sync::atomic::Ordering::Release);
    buffer.save_phase = SavePhase::Idle;
    buffer.refresh_dirty();
    Ok(SaveOutcome::Committed {
        revision: completion.revision,
    })
}

/// Returns the committed revision and current dirty state without changing retained journals.
fn durability_uncertain(buffer: &mut TextBuffer, completion: &SaveCompletion) -> SaveOutcome {
    buffer.pending_completion = Some(completion.clone());
    buffer.remap_pending = true;
    buffer.save_phase = SavePhase::RemapPending;
    buffer.refresh_dirty();
    let dirty = buffer.is_dirty();
    SaveOutcome::CommittedDurabilityUncertain {
        saved_revision: completion.revision,
        current_revision: buffer.revision,
        dirty,
    }
}

/// Marks a confirmed replacement as remap-pending without implying a rollback.
fn remap_pending(buffer: &mut TextBuffer, completion: &SaveCompletion) -> SaveOutcome {
    buffer.pending_completion = Some(completion.clone());
    buffer.remap_pending = true;
    buffer.save_phase = SavePhase::RemapPending;
    buffer.refresh_dirty();
    SaveOutcome::CommittedRemapPending {
        revision: completion.revision,
        path: completion.target.clone(),
    }
}

/// Marks an ambiguous or mismatched committed result as requiring explicit recovery.
fn recovery_required(buffer: &mut TextBuffer, completion: &SaveCompletion) -> SaveOutcome {
    buffer.pending_completion = Some(completion.clone());
    buffer.save_phase = SavePhase::RecoveryRequired;
    buffer.remap_pending = true;
    buffer.refresh_dirty();
    SaveOutcome::RecoveryRequired {
        revision: completion.revision,
        path: completion.target.clone(),
    }
}

fn ensure_retry_digest(
    buffer: &mut TextBuffer,
    completion: &SaveCompletion,
) -> Result<(), BufferError> {
    if digest_still_matches(completion) {
        return Ok(());
    }
    let _ = recovery_required(buffer, completion);
    Err(BufferError::IoFailure)
}

/// Retries directory sync, any missing rotation, and owner-thread adoption after a pending save.
pub(crate) fn retry_remap(buffer: &mut TextBuffer) -> Result<(), BufferError> {
    if !buffer.remap_pending {
        return Err(BufferError::CompletionIdentityMismatch);
    }
    let mut completion = buffer
        .pending_completion
        .clone()
        .ok_or(BufferError::CompletionIdentityMismatch)?;
    if !completion_owned(buffer, &completion) {
        return Err(BufferError::CompletionIdentityMismatch);
    }
    let recovery = completion.recovery.clone();
    let worker = completion.worker.clone();
    let publication = match recovery.as_ref() {
        Some(stream) => Some(
            stream
                .begin_publication_with_worker(worker.as_deref())
                .map_err(super::super::recovery_to_buffer)?,
        ),
        None => None,
    };
    ensure_retry_digest(buffer, &completion)?;
    crate::buffer::mmap_win32::sync_parent_dir(&completion.target)
        .map_err(|_| BufferError::IoFailure)?;
    if completion.rotation.is_none()
        && let Some(guard) = publication.as_ref()
    {
        let identity = completion.fingerprint.ok_or(BufferError::IoFailure)?;
        let encoded = completion.published_digest.ok_or(BufferError::IoFailure)?;
        let rotation = guard
            .ensure_rotation(
                identity,
                ContentDigest::new(encoded.hash, encoded.length),
                completion.old_generation,
                completion.revision,
                completion.saved_history_state,
                completion.save_intent.as_ref(),
            )
            .map_err(super::super::recovery_to_buffer)?;
        completion.rotation = Some(rotation);
    }
    ensure_retry_digest(buffer, &completion)?;
    if let (Some(guard), Some(rotation)) = (publication.as_ref(), completion.rotation.as_ref()) {
        guard
            .cleanup(rotation, CleanupPolicy::RetireOldAndEmpty)
            .map_err(super::super::recovery_to_buffer)?;
    }
    drop(publication);
    completion.outcome = SaveOutcome::Committed {
        revision: completion.revision,
    };
    completion.phase = SavePhase::Committed;
    completion.preserve_old = false;
    match reconcile_valid(buffer, completion)? {
        SaveOutcome::Committed { .. } => Ok(()),
        _ => Err(BufferError::IoFailure),
    }
}
