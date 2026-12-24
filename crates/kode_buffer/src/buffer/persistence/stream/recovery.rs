// @author kongweiguang
#![deny(unsafe_code)]

//! Read-only disk classification and deterministic generation replay.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::buffer::piece_table::PieceTable;
use crate::{DocumentId, DocumentRevision, HistoryStateId};

use super::{RecoveryError, RecoveryResult, RecoveryStream, fingerprint_or_none, has_magic};
use crate::buffer::persistence::manifest::{
    RecoveryManifest, RecoveryStatus, SaveIntent, read_manifest,
};
use crate::buffer::persistence::{journal, save};

/// A recovery result together with the manifest and revision adopted by the caller.
#[derive(Clone, Debug)]
pub struct RecoveryReport {
    status: RecoveryStatus,
    manifest: RecoveryManifest,
    revision: DocumentRevision,
    saved_revision: DocumentRevision,
    saved_history_state: HistoryStateId,
    replayed: bool,
}

impl RecoveryReport {
    #[must_use]
    /// Returns the structured recovery classification.
    pub const fn status(&self) -> &RecoveryStatus {
        &self.status
    }
    #[must_use]
    /// Returns the manifest used for this recovery decision.
    pub const fn manifest(&self) -> &RecoveryManifest {
        &self.manifest
    }
    #[must_use]
    /// Returns the revision that the caller should expose.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }
    #[must_use]
    /// Returns the revision confirmed in the current disk baseline.
    pub const fn saved_revision(&self) -> DocumentRevision {
        self.saved_revision
    }
    #[must_use]
    /// Returns the history savepoint confirmed in the current disk baseline.
    pub const fn saved_history_state(&self) -> HistoryStateId {
        self.saved_history_state
    }
    /// Returns whether any journal group was applied to the candidate table.
    pub const fn replayed(&self) -> bool {
        self.replayed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiskState {
    OldBaseline,
    PublishedSave,
}

#[derive(Clone, Copy, Debug)]
struct BaselineChoice {
    skip_through: DocumentRevision,
    saved_revision: DocumentRevision,
    saved_history_state: HistoryStateId,
}

impl RecoveryStream {
    /// Inspects this locked stream without replaying or changing a candidate table.
    pub fn inspect(&self) -> RecoveryResult<RecoveryStatus> {
        let _admission = self.lock_admission()?;
        let _operation = self.lock_operation()?;
        let manifest = read_manifest(&self.paths.manifest_path())?.ok_or_else(|| {
            RecoveryError::InvalidState("recovery manifest is missing".to_string())
        })?;
        if let Some(intent) = manifest.discard() {
            return Ok(RecoveryStatus::Discarded {
                generation: intent.generation(),
            });
        }
        let generation = manifest.active_generation();
        let path = self.paths.journal_path(generation);
        if !path.exists() {
            verify_manifest_baseline(self.target(), &manifest)?;
            return Ok(RecoveryStatus::Clean);
        }
        if has_magic(&path, b"KODEJ02\0")? {
            return Ok(RecoveryStatus::LegacyV2ConfirmationRequired { path });
        }
        let file = File::open(&path)?;
        let scan = journal::scan_file_any(&file)?;
        if scan.last_discard_intent.is_some() {
            return Ok(RecoveryStatus::Discarded { generation });
        }
        if scan.source != manifest.baseline() {
            return Err(RecoveryError::RecoveryRequired);
        }
        let intent = latest_intent(&manifest, scan.last_save_intent.as_ref());
        if let Some(intent) = intent.as_ref() {
            let _ = classify_disk(self.target(), intent)?;
        } else {
            verify_manifest_baseline(self.target(), &manifest)?;
        }
        if scan.doc_group_count == 0 {
            Ok(RecoveryStatus::Clean)
        } else {
            Ok(RecoveryStatus::RecoveryAvailable {
                generation,
                revision: DocumentRevision::new(scan.committed_doc_rev),
            })
        }
    }

    /// Returns the current structured status without replaying journal contents.
    pub fn status(&self) -> RecoveryResult<RecoveryStatus> {
        self.inspect()
    }

    /// Replays the valid generation into `table` and returns its structured status.
    pub fn recover(&self, table: &mut PieceTable) -> RecoveryResult<RecoveryStatus> {
        Ok(self.recover_report(table)?.status)
    }

    /// Returns the full recovery decision for buffer lifecycle integration.
    pub fn recover_report(&self, table: &mut PieceTable) -> RecoveryResult<RecoveryReport> {
        let _admission = self.lock_admission()?;
        let _operation = self.lock_operation()?;
        let manifest = read_manifest(&self.paths.manifest_path())?.ok_or(
            RecoveryError::InvalidState("recovery manifest disappeared while locked".to_string()),
        )?;
        if let Some(intent) = manifest.discard() {
            let generation = intent.generation();
            let revision = manifest.saved_rev();
            return Ok(report(
                RecoveryStatus::Discarded { generation },
                manifest,
                revision,
                false,
            ));
        }
        let generation = manifest.active_generation();
        let path = self.paths.journal_path(generation);
        if !path.exists() {
            if manifest.pending_save().is_some() {
                return Err(RecoveryError::RecoveryRequired);
            }
            verify_manifest_baseline(self.target(), &manifest)?;
            return Ok(report(
                RecoveryStatus::Clean,
                manifest.clone(),
                manifest.saved_rev(),
                false,
            ));
        }
        if has_magic(&path, b"KODEJ02\0")? {
            return Ok(report(
                RecoveryStatus::LegacyV2ConfirmationRequired { path },
                manifest,
                DocumentRevision::INITIAL,
                false,
            ));
        }
        let file = File::open(&path)?;
        let scan = journal::scan_file_any(&file)?;
        if scan.last_discard_intent.is_some() {
            return Ok(report(
                RecoveryStatus::Discarded { generation },
                manifest.clone(),
                manifest.saved_rev(),
                false,
            ));
        }
        if scan.source != manifest.baseline() {
            return Err(RecoveryError::RecoveryRequired);
        }
        let choice = choose_baseline(self, &manifest, scan.last_save_intent.as_ref())?;
        let replayed_revision = journal::load_wal_file_filtered(&path, table, choice.skip_through)?;
        let replayed = replayed_revision.is_some();
        let revision = replayed_revision.unwrap_or(choice.skip_through);
        let status = if scan.doc_group_count == 0 && !replayed {
            RecoveryStatus::Clean
        } else {
            RecoveryStatus::RecoveryAvailable {
                generation,
                revision,
            }
        };
        Ok(report_with_baseline(
            status,
            manifest,
            revision,
            choice.saved_revision,
            choice.saved_history_state,
            replayed,
        ))
    }

    /// Opens and inspects a target, mapping contention and legacy states explicitly.
    pub fn inspect_target(target: &Path, id: DocumentId) -> RecoveryResult<RecoveryStatus> {
        match Self::open_existing(target, id) {
            Ok(stream) => stream.inspect(),
            Err(RecoveryError::LegacyV2ConfirmationRequired(path)) => {
                Ok(RecoveryStatus::LegacyV2ConfirmationRequired { path })
            }
            Err(RecoveryError::StreamLocked(path)) => Ok(RecoveryStatus::StreamLocked { path }),
            Err(error) => Err(error),
        }
    }
}

fn choose_baseline(
    stream: &RecoveryStream,
    manifest: &RecoveryManifest,
    scanned: Option<&SaveIntent>,
) -> RecoveryResult<BaselineChoice> {
    let intent = latest_intent(manifest, scanned);
    match intent.as_ref() {
        Some(intent) => match classify_disk(stream.target(), intent)? {
            DiskState::PublishedSave => Ok(BaselineChoice {
                skip_through: intent.saved_rev(),
                saved_revision: intent.saved_rev(),
                saved_history_state: intent.saved_history_state(),
            }),
            DiskState::OldBaseline => Ok(BaselineChoice {
                skip_through: manifest.saved_rev(),
                saved_revision: manifest.saved_rev(),
                saved_history_state: manifest.saved_history_state(),
            }),
        },
        None => {
            verify_manifest_baseline(stream.target(), manifest)?;
            Ok(BaselineChoice {
                skip_through: manifest.saved_rev(),
                saved_revision: manifest.saved_rev(),
                saved_history_state: manifest.saved_history_state(),
            })
        }
    }
}

fn latest_intent(manifest: &RecoveryManifest, scanned: Option<&SaveIntent>) -> Option<SaveIntent> {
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

fn classify_disk(target: &Path, intent: &SaveIntent) -> RecoveryResult<DiskState> {
    let actual_identity = fingerprint_or_none(target)?;
    // Identity wins when old and new contents are identical but revisions differ.
    if actual_identity == intent.old_baseline() {
        return Ok(DiskState::OldBaseline);
    }
    let actual_digest = save::file_hash(target).ok_or(RecoveryError::RecoveryRequired)?;
    let expected = intent.expected_digest();
    let digest_matches =
        actual_digest.hash == expected.hash() && actual_digest.length == expected.length();
    if let Some(expected_identity) = intent.expected_identity() {
        if actual_identity == Some(expected_identity) && digest_matches {
            return Ok(DiskState::PublishedSave);
        }
        return Err(RecoveryError::RecoveryRequired);
    }
    // Before post-publish identity is recorded, a matching digest is the J09 evidence.
    if digest_matches {
        return Ok(DiskState::PublishedSave);
    }
    Err(RecoveryError::RecoveryRequired)
}

fn verify_manifest_baseline(target: &Path, manifest: &RecoveryManifest) -> RecoveryResult<()> {
    if fingerprint_or_none(target)? != manifest.baseline() {
        return Err(RecoveryError::RecoveryRequired);
    }
    if let Some(expected) = manifest.saved_digest() {
        let actual = save::file_hash(target).ok_or(RecoveryError::RecoveryRequired)?;
        if actual.hash != expected.hash() || actual.length != expected.length() {
            return Err(RecoveryError::RecoveryRequired);
        }
    }
    Ok(())
}

fn report(
    status: RecoveryStatus,
    manifest: RecoveryManifest,
    revision: DocumentRevision,
    replayed: bool,
) -> RecoveryReport {
    let saved_revision = manifest.saved_rev();
    let saved_history_state = manifest.saved_history_state();
    RecoveryReport {
        status,
        manifest,
        revision,
        saved_revision,
        saved_history_state,
        replayed,
    }
}

fn report_with_baseline(
    status: RecoveryStatus,
    manifest: RecoveryManifest,
    revision: DocumentRevision,
    saved_revision: DocumentRevision,
    saved_history_state: HistoryStateId,
    replayed: bool,
) -> RecoveryReport {
    RecoveryReport {
        status,
        manifest,
        revision,
        saved_revision,
        saved_history_state,
        replayed,
    }
}

/// Maps a legacy path into a status without opening or replaying its contents.
#[must_use]
pub fn legacy_status(path: PathBuf) -> RecoveryStatus {
    RecoveryStatus::LegacyV2ConfirmationRequired { path }
}

/// Converts an I/O error into the recovery error channel without hiding its kind.
pub fn recovery_io(error: io::Error) -> RecoveryError {
    RecoveryError::Io(error)
}
