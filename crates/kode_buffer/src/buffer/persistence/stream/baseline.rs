// @author kongweiguang
#![deny(unsafe_code)]

//! Single-handle baseline classification and rotation evidence.

use std::fs::File;
use std::path::Path;

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{DocumentRevision, HistoryStateId};

use super::super::manifest::{ContentDigest, RecoveryManifest, SaveIntent};
use super::super::save;
use super::{RecoveryError, RecoveryResult, RecoveryStream};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiskState {
    OldBaseline,
    PublishedSave,
}

/// Identity, digest, and handle captured by one baseline observation.
#[derive(Debug)]
pub(super) struct VerifiedBaseline {
    pub(super) identity: FileFingerprint,
    pub(super) digest: ContentDigest,
    pub(super) file: Option<File>,
}

#[derive(Debug)]
pub(super) struct BaselineChoice {
    pub(super) skip_through: DocumentRevision,
    pub(super) saved_revision: DocumentRevision,
    pub(super) saved_history_state: HistoryStateId,
    pub(super) baseline: Option<VerifiedBaseline>,
    pub(super) finish_rotation: Option<SaveIntent>,
}

#[derive(Debug)]
pub(super) struct DiskObservation {
    state: DiskState,
    identity: Option<FileFingerprint>,
    digest: Option<save::EncodedFile>,
    file: Option<File>,
}

/// Chooses the replay baseline and retains one verified handle for rotation.
pub(super) fn choose_baseline(
    stream: &RecoveryStream,
    manifest: &RecoveryManifest,
    scanned: Option<&SaveIntent>,
) -> RecoveryResult<BaselineChoice> {
    let intent = latest_intent(manifest, scanned);
    match intent.as_ref() {
        Some(intent) => {
            let DiskObservation {
                state,
                identity,
                digest,
                file,
            } = classify_disk(stream.target(), intent)?;
            let baseline = match (identity, digest) {
                (Some(identity), Some(encoded)) => Some(VerifiedBaseline {
                    identity,
                    digest: ContentDigest::new(encoded.hash, encoded.length),
                    file,
                }),
                _ => None,
            };
            match state {
                DiskState::PublishedSave => {
                    if baseline.is_none() {
                        return Err(RecoveryError::RecoveryRequired);
                    }
                    Ok(BaselineChoice {
                        skip_through: intent.saved_rev(),
                        saved_revision: intent.saved_rev(),
                        saved_history_state: intent.saved_history_state(),
                        baseline,
                        finish_rotation: Some(intent.clone()),
                    })
                }
                DiskState::OldBaseline => Ok(BaselineChoice {
                    skip_through: manifest.saved_rev(),
                    saved_revision: manifest.saved_rev(),
                    saved_history_state: manifest.saved_history_state(),
                    baseline,
                    finish_rotation: None,
                }),
            }
        }
        None => {
            let baseline = verified_manifest_baseline(stream.target(), manifest)?;
            Ok(BaselineChoice {
                skip_through: manifest.saved_rev(),
                saved_revision: manifest.saved_rev(),
                saved_history_state: manifest.saved_history_state(),
                baseline,
                finish_rotation: None,
            })
        }
    }
}

/// Opens and verifies the manifest baseline through one retained handle.
pub(super) fn verified_manifest_baseline(
    target: &Path,
    manifest: &RecoveryManifest,
) -> RecoveryResult<Option<VerifiedBaseline>> {
    match crate::buffer::mmap_win32::open_wal_exclusive(target, false) {
        Ok(file) => {
            let identity = crate::buffer::mmap_win32::fingerprint_open_file(&file)
                .map_err(RecoveryError::Io)?;
            if manifest.baseline() != Some(identity) {
                return Err(RecoveryError::RecoveryRequired);
            }
            let encoded = save::file_hash_open(&file).ok_or(RecoveryError::RecoveryRequired)?;
            let digest = ContentDigest::new(encoded.hash, encoded.length);
            if manifest
                .saved_digest()
                .is_some_and(|expected| expected != digest)
            {
                return Err(RecoveryError::RecoveryRequired);
            }
            Ok(Some(VerifiedBaseline {
                identity,
                digest,
                file: Some(file),
            }))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if manifest.baseline().is_some() || manifest.saved_digest().is_some() {
                return Err(RecoveryError::RecoveryRequired);
            }
            Ok(None)
        }
        Err(error) => Err(RecoveryError::Io(error)),
    }
}

/// Selects the newest save intent from the manifest and scanned generation.
pub(super) fn latest_intent(
    manifest: &RecoveryManifest,
    scanned: Option<&SaveIntent>,
) -> Option<SaveIntent> {
    match (manifest.pending_save(), scanned) {
        (Some(left), Some(right)) => {
            if right.save_operation_id() > left.save_operation_id() {
                Some(right.clone())
            } else {
                Some(left.clone())
            }
        }
        (Some(left), None) => Some(left.clone()),
        (None, Some(right)) => Some(right.clone()),
        (None, None) => None,
    }
}

/// Classifies a target through one handle used for both identity and digest.
pub(super) fn classify_disk(target: &Path, intent: &SaveIntent) -> RecoveryResult<DiskObservation> {
    let (file, actual_identity, actual_digest) =
        match crate::buffer::mmap_win32::open_wal_exclusive(target, false) {
            Ok(file) => {
                let identity = crate::buffer::mmap_win32::fingerprint_open_file(&file)
                    .map_err(RecoveryError::Io)?;
                let digest = save::file_hash_open(&file).ok_or(RecoveryError::RecoveryRequired)?;
                (Some(file), Some(identity), Some(digest))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (None, None, None),
            Err(error) => return Err(RecoveryError::Io(error)),
        };
    let state = if actual_identity == intent.old_baseline() {
        DiskState::OldBaseline
    } else {
        let expected = intent.expected_digest();
        let digest_matches = actual_digest.is_some_and(|actual| {
            actual.hash == expected.hash() && actual.length == expected.length()
        });
        if let Some(expected_identity) = intent.expected_identity() {
            if actual_identity == Some(expected_identity) && digest_matches {
                DiskState::PublishedSave
            } else {
                return Err(RecoveryError::RecoveryRequired);
            }
        } else if digest_matches {
            DiskState::PublishedSave
        } else {
            return Err(RecoveryError::RecoveryRequired);
        }
    };
    Ok(DiskObservation {
        state,
        identity: actual_identity,
        digest: actual_digest,
        file,
    })
}
