// @author kongweiguang
#![deny(unsafe_code)]

//! Durable save intent, file publication, manifest rotation, and cleanup sequencing.

use std::path::Path;

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::{SaveOutcome, SavePhase};
use crate::{BufferError, DocumentRevision};

use super::codec::{EncodedFile, file_hash, write_and_flush};
use super::{
    OwnedPublication, OwnedTempFile, PublishMode, SaveCompletion, SaveFaultPoint, SaveHooks,
    SaveSession, is_recovery_required, is_target_mismatch, validate_target,
};
use crate::buffer::persistence::manifest::{ContentDigest, SaveIntent};
use crate::buffer::persistence::stream::{CleanupPolicy, PublicationGuard, Rotation};
use crate::buffer::persistence::{journal, recovery_to_buffer};

#[derive(Clone, Default)]
struct CompletionMetadata {
    fingerprint: Option<FileFingerprint>,
    digest: Option<EncodedFile>,
    intent: Option<SaveIntent>,
    rotation: Option<Rotation>,
    preserve_old: bool,
}

impl SaveSession {
    /// Writes, validates, and atomically publishes the pinned snapshot.
    #[allow(
        clippy::too_many_lines,
        reason = "The durable intent-publication-rotation ordering must remain in one critical section."
    )]
    pub fn publish(mut self, hooks: &dyn SaveHooks) -> SaveCompletion {
        self.handed_off = true;
        self.phase = SavePhase::Writing;
        let mut temporary = match OwnedTempFile::create(&self.target, self.id) {
            Ok(temporary) => temporary,
            Err(error) => return SaveCompletion::aborted(&self, SavePhase::Writing, error),
        };
        let encoded = match write_and_flush(&self, hooks, &mut temporary) {
            Ok(encoded) => encoded,
            Err(error) => {
                return SaveCompletion::aborted(&self, SavePhase::Writing, error);
            }
        };
        if hooks.fail_at(SaveFaultPoint::BeforeReplace) {
            return SaveCompletion::aborted(&self, SavePhase::Publishing, BufferError::IoFailure);
        }
        self.phase = SavePhase::Validating;
        if let Err(error) = validate_target(&self) {
            return SaveCompletion::aborted(&self, SavePhase::Conflict, error);
        }
        self.phase = SavePhase::Publishing;
        let intent = save_intent(&self, encoded);
        let publication = match self.recovery.as_ref() {
            Some(stream) => match stream.begin_publication_with_worker(self.worker.as_deref()) {
                Ok(guard) => Some(guard),
                Err(error) => {
                    return SaveCompletion::aborted(
                        &self,
                        SavePhase::Publishing,
                        recovery_to_buffer(error),
                    );
                }
            },
            None => None,
        };
        if hooks.fail_at(SaveFaultPoint::BeforeSaveIntent) {
            return SaveCompletion::aborted(&self, SavePhase::Publishing, BufferError::IoFailure);
        }
        if let Some(guard) = publication.as_ref() {
            if let Err(error) = guard.persist_save_intent(&intent) {
                return completion(
                    &self,
                    &CompletionMetadata {
                        intent: Some(intent),
                        preserve_old: true,
                        ..CompletionMetadata::default()
                    },
                    SaveOutcome::Aborted {
                        phase: SavePhase::Publishing,
                        error: recovery_to_buffer(error),
                    },
                    SavePhase::Publishing,
                );
            }
        } else if let Err(error) = append_legacy_intent(&self, &intent) {
            return SaveCompletion::aborted(&self, SavePhase::Publishing, error);
        }
        if hooks.fail_at(SaveFaultPoint::AfterSaveIntentBeforeReplace) {
            return completion(
                &self,
                &CompletionMetadata {
                    intent: Some(intent),
                    preserve_old: true,
                    ..CompletionMetadata::default()
                },
                SaveOutcome::Aborted {
                    phase: SavePhase::Publishing,
                    error: BufferError::IoFailure,
                },
                SavePhase::Publishing,
            );
        }
        // Recheck identity inside the stream critical section, immediately before replacement.
        if let Err(error) = validate_target(&self) {
            return completion(
                &self,
                &CompletionMetadata {
                    intent: Some(intent),
                    preserve_old: true,
                    ..CompletionMetadata::default()
                },
                SaveOutcome::Aborted {
                    phase: SavePhase::Conflict,
                    error,
                },
                SavePhase::Conflict,
            );
        }
        match publish_target(&self, temporary, encoded) {
            PublicationState::Committed(owned_publication) => committed_completion(
                &self,
                hooks,
                encoded,
                publication.as_ref(),
                intent,
                owned_publication,
            ),
            PublicationState::Conflict => completion(
                &self,
                &CompletionMetadata {
                    intent: Some(intent),
                    preserve_old: true,
                    ..CompletionMetadata::default()
                },
                SaveOutcome::Aborted {
                    phase: SavePhase::Conflict,
                    error: BufferError::ExternalConflict,
                },
                SavePhase::Conflict,
            ),
            PublicationState::Aborted => completion(
                &self,
                &CompletionMetadata {
                    intent: Some(intent),
                    preserve_old: true,
                    ..CompletionMetadata::default()
                },
                SaveOutcome::Aborted {
                    phase: SavePhase::Aborted,
                    error: BufferError::IoFailure,
                },
                SavePhase::Aborted,
            ),
            PublicationState::Indeterminate => completion(
                &self,
                &CompletionMetadata {
                    intent: Some(intent),
                    preserve_old: true,
                    ..CompletionMetadata::default()
                },
                SaveOutcome::RecoveryRequired {
                    revision: self.revision,
                    path: self.target.clone(),
                },
                SavePhase::RecoveryRequired,
            ),
        }
    }
}

fn save_intent(session: &SaveSession, encoded: EncodedFile) -> SaveIntent {
    SaveIntent::new(
        session.recovery_id,
        session.operation,
        session.source_fingerprint,
        session.revision,
        session.history_state_id,
        ContentDigest::new(encoded.hash, encoded.length),
        session.old_generation,
    )
}

fn append_legacy_intent(session: &SaveSession, intent: &SaveIntent) -> Result<(), BufferError> {
    journal::append_save_intent(&session.target, session.id, intent)
        .map_err(|_| BufferError::IoFailure)?;
    Ok(())
}

/// Publishes a validated temporary file and resolves ambiguous replacement errors.
fn publish_target(
    session: &SaveSession,
    temporary: OwnedTempFile,
    encoded: EncodedFile,
) -> PublicationState {
    let mode = if session.source_fingerprint.is_some() {
        PublishMode::Replace
    } else {
        PublishMode::CreateNew
    };
    let publication = temporary.publish(&session.target, mode, session.source_fingerprint);
    match publication {
        Ok(publication) => return PublicationState::Committed(Some(publication)),
        Err(error) if is_target_mismatch(&error) => return PublicationState::Conflict,
        Err(error) if is_recovery_required(&error) => {
            return PublicationState::Indeterminate;
        }
        Err(_) => {}
    }
    if session.source_fingerprint.is_none() {
        return if session.target.exists() {
            PublicationState::Conflict
        } else {
            PublicationState::Aborted
        };
    }
    reconcile_failed_publication(session, encoded)
}

/// Converts a confirmed replacement into a committed completion or a pending result.
#[allow(
    clippy::too_many_lines,
    reason = "Directory validation, rotation, and cleanup share one completion metadata flow."
)]
fn committed_completion(
    session: &SaveSession,
    hooks: &dyn SaveHooks,
    encoded: EncodedFile,
    publication: Option<&PublicationGuard<'_>>,
    intent: SaveIntent,
    mut owned_publication: Option<OwnedPublication>,
) -> SaveCompletion {
    let directory_synced = !hooks.fail_at(SaveFaultPoint::AfterReplaceBeforeDirSync)
        && crate::buffer::mmap_win32::sync_parent_dir(&session.target).is_ok();
    let fingerprint = crate::buffer::mmap_win32::fingerprint(&session.target).ok();
    let Some(identity) = fingerprint else {
        return recovery_completion(session, encoded, intent, None);
    };
    let mut metadata = CompletionMetadata {
        fingerprint: Some(identity),
        digest: Some(encoded),
        intent: Some(intent),
        preserve_old: true,
        ..CompletionMetadata::default()
    };
    if !directory_synced {
        return completion(
            session,
            &metadata,
            SaveOutcome::CommittedDurabilityUncertain {
                saved_revision: session.revision,
                current_revision: session.revision,
                dirty: false,
            },
            SavePhase::RemapPending,
        );
    }
    let Some(guard) = publication else {
        let phase = if hooks.fail_at(SaveFaultPoint::AfterReplaceBeforeRemap) {
            SavePhase::RemapPending
        } else {
            SavePhase::Committed
        };
        let outcome = outcome_for_phase(session.revision, &session.target, phase);
        metadata.preserve_old = phase == SavePhase::RemapPending;
        if phase == SavePhase::Committed
            && owned_publication
                .as_mut()
                .is_some_and(|publication| publication.commit().is_err())
        {
            return completion(
                session,
                &metadata,
                SaveOutcome::CommittedRemapPending {
                    revision: session.revision,
                    path: session.target.clone(),
                },
                SavePhase::RemapPending,
            );
        }
        return completion(session, &metadata, outcome, phase);
    };
    if let Err(_error) = guard.mark_published(identity) {
        return completion(
            session,
            &metadata,
            SaveOutcome::RecoveryRequired {
                revision: session.revision,
                path: session.target.clone(),
            },
            SavePhase::RecoveryRequired,
        );
    }
    if file_hash(&session.target).is_none_or(|actual| actual != encoded) {
        return completion(
            session,
            &metadata,
            SaveOutcome::RecoveryRequired {
                revision: session.revision,
                path: session.target.clone(),
            },
            SavePhase::RecoveryRequired,
        );
    }
    if hooks.fail_at(SaveFaultPoint::BeforeManifestRotation) {
        return completion(
            session,
            &metadata,
            SaveOutcome::RecoveryRequired {
                revision: session.revision,
                path: session.target.clone(),
            },
            SavePhase::RecoveryRequired,
        );
    }
    let digest = ContentDigest::new(encoded.hash, encoded.length);
    let rotation = match guard.rotate(identity, digest) {
        Ok(rotation) => rotation,
        Err(_) => {
            return completion(
                session,
                &metadata,
                SaveOutcome::RecoveryRequired {
                    revision: session.revision,
                    path: session.target.clone(),
                },
                SavePhase::RecoveryRequired,
            );
        }
    };
    metadata.rotation = Some(rotation.clone());
    if hooks.fail_at(SaveFaultPoint::AfterManifestRotationBeforeCleanup) {
        return completion(
            session,
            &metadata,
            SaveOutcome::CommittedRemapPending {
                revision: session.revision,
                path: session.target.clone(),
            },
            SavePhase::RemapPending,
        );
    }
    let preserve_old = hooks.fail_at(SaveFaultPoint::AfterReplaceBeforeRemap);
    metadata.preserve_old = preserve_old;
    if hooks.fail_at(SaveFaultPoint::BeforeJournalDelete) {
        return completion(
            session,
            &metadata,
            SaveOutcome::CommittedRemapPending {
                revision: session.revision,
                path: session.target.clone(),
            },
            SavePhase::RemapPending,
        );
    }
    if guard
        .cleanup(
            &rotation,
            if preserve_old {
                CleanupPolicy::PreserveForRemap
            } else {
                CleanupPolicy::RetireOldAndEmpty
            },
        )
        .is_err()
    {
        return completion(
            session,
            &metadata,
            SaveOutcome::CommittedRemapPending {
                revision: session.revision,
                path: session.target.clone(),
            },
            SavePhase::RemapPending,
        );
    }
    let phase = if preserve_old {
        SavePhase::RemapPending
    } else {
        SavePhase::Committed
    };
    let outcome = outcome_for_phase(session.revision, &session.target, phase);
    if phase == SavePhase::Committed
        && owned_publication
            .as_mut()
            .is_some_and(|publication| publication.commit().is_err())
    {
        return completion(
            session,
            &metadata,
            SaveOutcome::CommittedRemapPending {
                revision: session.revision,
                path: session.target.clone(),
            },
            SavePhase::RemapPending,
        );
    }
    completion(session, &metadata, outcome, phase)
}

fn recovery_completion(
    session: &SaveSession,
    encoded: EncodedFile,
    intent: SaveIntent,
    rotation: Option<Rotation>,
) -> SaveCompletion {
    completion(
        session,
        &CompletionMetadata {
            digest: Some(encoded),
            intent: Some(intent),
            rotation,
            preserve_old: true,
            ..CompletionMetadata::default()
        },
        SaveOutcome::RecoveryRequired {
            revision: session.revision,
            path: session.target.clone(),
        },
        SavePhase::RecoveryRequired,
    )
}

fn outcome_for_phase(revision: DocumentRevision, target: &Path, phase: SavePhase) -> SaveOutcome {
    if phase == SavePhase::RemapPending {
        SaveOutcome::CommittedRemapPending {
            revision,
            path: target.to_path_buf(),
        }
    } else {
        SaveOutcome::Committed { revision }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "The completion constructor is the single mapping point for all durable metadata."
)]
fn completion(
    session: &SaveSession,
    metadata: &CompletionMetadata,
    outcome: SaveOutcome,
    phase: SavePhase,
) -> SaveCompletion {
    SaveCompletion {
        id: session.id,
        target: session.target.clone(),
        metadata: session.metadata.clone(),
        revision: session.revision,
        saved_history_state: session.history_state_id,
        source_generation: session.source_generation,
        next_source_generation: session.next_source_generation,
        fingerprint: metadata.fingerprint,
        published_digest: metadata.digest,
        outcome,
        phase,
        recovery: session.recovery.clone(),
        worker: session.worker.clone(),
        inflight_pin: session.inflight_pin.clone(),
        recovery_id: session.recovery_id,
        operation: session.operation,
        old_generation: session.old_generation,
        save_intent: metadata.intent.clone(),
        rotation: metadata.rotation.clone(),
        preserve_old: metadata.preserve_old,
    }
}

/// Distinguishes a committed replacement from an intact old file after an ambiguous OS error.
fn reconcile_failed_publication(session: &SaveSession, expected: EncodedFile) -> PublicationState {
    if file_hash(&session.target).is_some_and(|actual| actual == expected) {
        return PublicationState::Committed(None);
    }
    if session.source_fingerprint.is_some_and(|source| {
        crate::buffer::mmap_win32::fingerprint(&session.target).ok() == Some(source)
    }) {
        PublicationState::Aborted
    } else {
        PublicationState::Indeterminate
    }
}

#[derive(Debug)]
enum PublicationState {
    Committed(Option<OwnedPublication>),
    Conflict,
    Aborted,
    Indeterminate,
}
