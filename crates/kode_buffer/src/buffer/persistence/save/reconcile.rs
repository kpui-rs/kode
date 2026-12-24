// @author kongweiguang
#![deny(unsafe_code)]

//! Owner-thread save reconciliation for successful, aborted, and pending writes.

use std::fs;

use crate::buffer::SavePhase;
use crate::{BufferError, DocumentRevision, SaveOutcome, TextBuffer};

use super::{SaveCompletion, codec};

/// Reconciles a committed snapshot without clearing edits made after its pinned revision.
pub(crate) fn reconcile_save(
    buffer: &mut TextBuffer,
    completion: SaveCompletion,
) -> Result<SaveOutcome, BufferError> {
    if let Some(outcome) = validate_completion(buffer, &completion)? {
        return Ok(outcome);
    }
    buffer.save_phase = SavePhase::Reconciling;
    adopt_committed_metadata(buffer, &completion);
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
        return Ok(remap_pending(
            buffer,
            completion.revision,
            &completion.target,
        ));
    }
    adopt_saved_root(buffer, &completion)
}

/// Rejects stale completions and returns any outcome that needs no further reconciliation.
fn validate_completion(
    buffer: &mut TextBuffer,
    completion: &SaveCompletion,
) -> Result<Option<SaveOutcome>, BufferError> {
    let same_target = completion.id == buffer.id
        && buffer.metadata.path.as_deref() == Some(completion.target.as_path());
    if !same_target {
        if is_committed(&completion.outcome) {
            return Ok(Some(recovery_required(buffer, completion)));
        }
        return Err(BufferError::ExternalConflict);
    }
    if let SaveOutcome::Aborted { phase, .. } = &completion.outcome {
        buffer.save_phase = *phase;
        return Ok(Some(completion.outcome.clone()));
    }
    if matches!(&completion.outcome, SaveOutcome::RecoveryRequired { .. }) {
        buffer.save_phase = SavePhase::RecoveryRequired;
        buffer.remap_pending = true;
        return Ok(Some(completion.outcome.clone()));
    }
    if completion.source_generation != buffer.source_generation
        || buffer.revision < completion.revision
    {
        return Ok(Some(recovery_required(buffer, completion)));
    }
    Ok(None)
}

/// Identifies outcomes that crossed the file replacement boundary.
fn is_committed(outcome: &SaveOutcome) -> bool {
    matches!(
        outcome,
        SaveOutcome::Committed { .. }
            | SaveOutcome::CommittedRemapPending { .. }
            | SaveOutcome::CommittedDurabilityUncertain { .. }
            | SaveOutcome::RecoveryRequired { .. }
    )
}

/// Records the newly published file baseline without changing the current document revision.
fn adopt_committed_metadata(buffer: &mut TextBuffer, completion: &SaveCompletion) {
    buffer.source_generation = completion.next_source_generation;
    buffer.saved_revision = completion.revision;
    buffer.external_fingerprint = completion.fingerprint;
    buffer.metadata.original_len =
        fs::metadata(&completion.target).map_or(buffer.table.len(), |item| item.len());
}

/// Rebases recovery data while retaining newer edits in the live piece table.
fn rebase_concurrent_edits(
    buffer: &mut TextBuffer,
    completion: &SaveCompletion,
) -> Result<SaveOutcome, BufferError> {
    buffer.dirty = true;
    let text = match buffer.table.read_text() {
        Ok(text) => text,
        Err(_) => return Ok(recovery_required(buffer, completion)),
    };
    if super::super::journal::rewrite_checkpoint_for_save(
        &completion.target,
        buffer.id,
        completion.fingerprint,
        buffer.revision,
        &text,
    )
    .is_err()
    {
        return Ok(recovery_required(buffer, completion));
    }
    buffer.queued_revision = buffer.revision;
    buffer.durable_revision = buffer.revision;
    if completion.phase == SavePhase::RemapPending {
        return Ok(remap_pending(
            buffer,
            completion.revision,
            &completion.target,
        ));
    }
    buffer.remap_pending = false;
    buffer.save_phase = SavePhase::Idle;
    Ok(SaveOutcome::Committed {
        revision: completion.revision,
    })
}

/// Adopts the verified saved root and clears its recovery records.
fn adopt_saved_root(
    buffer: &mut TextBuffer,
    completion: &SaveCompletion,
) -> Result<SaveOutcome, BufferError> {
    buffer.save_phase = SavePhase::Adopting;
    if let Some(expected) = completion.published_digest
        && expected.length < crate::MMAP_STRATEGY_THRESHOLD_BYTES
    {
        let verified =
            codec::file_hash(&completion.target).is_some_and(|actual| actual == expected);
        if !verified {
            return Ok(recovery_required(buffer, completion));
        }
    }
    let adopted = codec::table_from_saved_file(
        &completion.target,
        buffer.metadata.encoding,
        buffer.metadata.has_bom,
        buffer.metadata.strategy,
        buffer.metadata.source_policy,
    );
    let Ok((table, fingerprint, source_policy)) = adopted else {
        return Ok(remap_pending(
            buffer,
            completion.revision,
            &completion.target,
        ));
    };
    if completion
        .fingerprint
        .is_some_and(|expected| expected != fingerprint)
    {
        return Ok(recovery_required(buffer, completion));
    }
    buffer.table = table;
    buffer.external_fingerprint = Some(fingerprint);
    buffer.metadata.source_policy = source_policy;
    if super::super::journal::clear_wal(&completion.target, buffer.id).is_err() {
        return Ok(remap_pending(
            buffer,
            completion.revision,
            &completion.target,
        ));
    }
    buffer.queued_revision = completion.revision;
    buffer.durable_revision = completion.revision;
    buffer.dirty = false;
    buffer.remap_pending = false;
    buffer.save_phase = SavePhase::Idle;
    Ok(SaveOutcome::Committed {
        revision: completion.revision,
    })
}

/// Returns the committed revision and current dirty state without changing the retained journal.
fn durability_uncertain(buffer: &mut TextBuffer, completion: &SaveCompletion) -> SaveOutcome {
    let dirty = buffer.revision != completion.revision;
    buffer.dirty = dirty;
    buffer.remap_pending = true;
    buffer.save_phase = SavePhase::RemapPending;
    SaveOutcome::CommittedDurabilityUncertain {
        saved_revision: completion.revision,
        current_revision: buffer.revision,
        dirty,
    }
}

/// Marks a confirmed replacement as remap-pending without implying that it was rolled back.
fn remap_pending(
    buffer: &mut TextBuffer,
    revision: DocumentRevision,
    path: &std::path::Path,
) -> SaveOutcome {
    buffer.dirty = buffer.revision != revision;
    buffer.remap_pending = true;
    buffer.save_phase = SavePhase::RemapPending;
    SaveOutcome::CommittedRemapPending {
        revision,
        path: path.to_path_buf(),
    }
}

/// Marks an ambiguous or mismatched committed result as requiring explicit recovery.
fn recovery_required(buffer: &mut TextBuffer, completion: &SaveCompletion) -> SaveOutcome {
    buffer.save_phase = SavePhase::RecoveryRequired;
    buffer.remap_pending = true;
    SaveOutcome::RecoveryRequired {
        revision: completion.revision,
        path: completion.target.clone(),
    }
}
