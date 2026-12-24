// @author kongweiguang
#![deny(unsafe_code)]

//! Read-only disk classification and deterministic generation replay.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::buffer::piece_table::PieceTable;
use crate::{DocumentId, DocumentRevision, Edit, HistoryStateId};

use super::baseline::{
    VerifiedBaseline, choose_baseline, classify_disk, latest_intent, verified_manifest_baseline,
};
use super::fallback::{fallback_lineage_matches, fallback_source_matches, repair_fallback};
use super::publication::PublicationGuard;
use super::{RecoveryError, RecoveryResult, RecoveryStream, has_magic};
use crate::buffer::persistence::journal;
use crate::buffer::persistence::manifest::{
    ContentDigest, RecoveryManifest, RecoveryStatus, WalGeneration, read_manifest,
};

/// A recovery result together with the manifest and revision adopted by the caller.
#[derive(Clone, Debug)]
pub struct RecoveryReport {
    status: RecoveryStatus,
    manifest: RecoveryManifest,
    revision: DocumentRevision,
    saved_revision: DocumentRevision,
    saved_history_state: HistoryStateId,
    replayed: bool,
    undo_depth_replayed: u64,
    undo_edits: Vec<Edit>,
    forward_edits: Vec<Edit>,
    undo_unavailable_reason: Option<&'static str>,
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

    /// Returns how many replayed history transitions precede the recovered state.
    pub const fn undo_depth_replayed(&self) -> u64 {
        self.undo_depth_replayed
    }

    /// Alias emphasizing the recovered-history meaning of the replay depth.
    pub const fn recovered_undo_depth(&self) -> u64 {
        self.undo_depth_replayed
    }

    /// Returns inverse edits for the latest recovered logical delta.
    pub fn recovered_undo_edits(&self) -> &[Edit] {
        &self.undo_edits
    }

    /// Returns original forward edits for integration with `UndoTree`.
    pub fn recovered_forward_edits(&self) -> &[Edit] {
        &self.forward_edits
    }

    /// Returns why bounded recovered undo is unavailable, when applicable.
    pub const fn recovered_undo_unavailable_reason(&self) -> Option<&'static str> {
        self.undo_unavailable_reason
    }
}

#[derive(Clone, Debug)]
struct RecoveryEvidence {
    undo_edits: Vec<Edit>,
    forward_edits: Vec<Edit>,
    undo_unavailable_reason: Option<&'static str>,
    undo_depth_replayed: u64,
}

#[derive(Debug)]
pub(super) struct GenerationScan {
    pub(super) generation: WalGeneration,
    pub(super) path: PathBuf,
    pub(super) file: File,
    pub(super) report: journal::ScanReport,
}

impl RecoveryStream {
    /// Scans the active generation or preserves it and selects a compatible fallback.
    fn scan_generation(&self, manifest: &RecoveryManifest) -> RecoveryResult<GenerationScan> {
        let generation = manifest.active_generation();
        let path = self.paths.journal_path(generation);
        let file = File::open(&path)?;
        match journal::scan_file_any(&file) {
            Ok(report) => Ok(GenerationScan {
                generation,
                path,
                file,
                report,
            }),
            Err(error) if journal::is_incomplete_header(&error) => {
                if let Some(fallback) = self.fallback_generation(manifest, generation)? {
                    return Ok(fallback);
                }
                Err(journal::recovery_error(&path, error))
            }
            Err(error) => Err(journal::recovery_error(&path, error)),
        }
    }

    /// Searches newer-to-older artifacts without modifying the damaged active file.
    fn fallback_generation(
        &self,
        manifest: &RecoveryManifest,
        active: WalGeneration,
    ) -> RecoveryResult<Option<GenerationScan>> {
        verify_manifest_baseline(self.target(), manifest)?;
        for generation in self.paths.generation_candidates()? {
            if generation >= active || !fallback_lineage_matches(manifest, generation) {
                continue;
            }
            let path = self.paths.journal_path(generation);
            let file = match File::open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(RecoveryError::Io(error)),
            };
            let report = match journal::scan_file_any(&file) {
                Ok(report) => report,
                Err(_) => continue,
            };
            if report.last_discard_intent.is_some()
                || report.committed_doc_rev < manifest.saved_rev().raw()
                || !fallback_source_matches(manifest, generation, &report)
            {
                continue;
            }
            return Ok(Some(GenerationScan {
                generation,
                path,
                file,
                report,
            }));
        }
        Ok(None)
    }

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
        let active = manifest.active_generation();
        let active_path = self.paths.journal_path(active);
        if !active_path.exists() {
            verify_manifest_baseline(self.target(), &manifest)?;
            return Ok(RecoveryStatus::Clean);
        }
        if has_magic(&active_path, b"KODEJ02\0")? {
            return Ok(RecoveryStatus::LegacyV2ConfirmationRequired { path: active_path });
        }
        let scanned = self.scan_generation(&manifest)?;
        let generation = scanned.generation;
        let scan = scanned.report;
        if scan.last_discard_intent.is_some() {
            return Ok(RecoveryStatus::Discarded { generation });
        }
        if generation == active && scan.source != manifest.baseline() {
            return Err(RecoveryError::RecoveryRequired);
        }
        let scanned_intent = if generation == active {
            scan.last_save_intent.as_ref()
        } else {
            None
        };
        let intent = latest_intent(&manifest, scanned_intent);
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
    #[allow(
        clippy::too_many_lines,
        reason = "Classification, rotation finalization, and replay share one locked recovery transaction."
    )]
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
        let active = manifest.active_generation();
        let active_path = self.paths.journal_path(active);
        if !active_path.exists() {
            if manifest.pending_save().is_some() {
                return Err(RecoveryError::RecoveryRequired);
            }
            let baseline = verified_manifest_baseline(self.target(), &manifest)?;
            verify_or_rebuild_baseline(table, baseline.as_ref())?;
            return Ok(report(
                RecoveryStatus::Clean,
                manifest.clone(),
                manifest.saved_rev(),
                false,
            ));
        }
        if has_magic(&active_path, b"KODEJ02\0")? {
            return Ok(report(
                RecoveryStatus::LegacyV2ConfirmationRequired { path: active_path },
                manifest,
                DocumentRevision::INITIAL,
                false,
            ));
        }
        let scanned = self.scan_generation(&manifest)?;
        let (mut manifest, scanned) = if scanned.generation != active {
            repair_fallback(self, &manifest, scanned)?
        } else {
            (manifest, scanned)
        };
        let mut active = manifest.active_generation();
        let mut generation = scanned.generation;
        let mut path = scanned.path;
        let mut file = scanned.file;
        let mut scan = scanned.report;
        if scan.last_discard_intent.is_some() {
            return Ok(report(
                RecoveryStatus::Discarded { generation },
                manifest.clone(),
                manifest.saved_rev(),
                false,
            ));
        }
        if generation == active && scan.source != manifest.baseline() {
            return Err(RecoveryError::RecoveryRequired);
        }
        let scanned_intent = if generation == active {
            scan.last_save_intent.as_ref()
        } else {
            None
        };
        let choice = choose_baseline(self, &manifest, scanned_intent)?;
        verify_or_rebuild_baseline(table, choice.baseline.as_ref())?;
        let _rotation_evidence = match choice.finish_rotation.as_ref() {
            Some(intent) => {
                let baseline = choice
                    .baseline
                    .as_ref()
                    .ok_or(RecoveryError::RecoveryRequired)?;
                let guard = PublicationGuard::from_locked(self, _operation, _admission);
                if manifest.pending_save().is_none() {
                    guard.persist_save_intent(intent)?;
                }
                guard.mark_published(baseline.identity)?;
                let rotation = guard.rotate(baseline.identity, baseline.digest)?;
                let rotated_manifest =
                    read_manifest(&self.paths.manifest_path())?.ok_or_else(|| {
                        RecoveryError::InvalidState("rotated manifest is missing".to_string())
                    })?;
                let rotated_file = File::open(&rotation.new_path)?;
                let rotated_scan = journal::scan_file_any(&rotated_file)
                    .map_err(|error| journal::recovery_error(&rotation.new_path, error))?;
                if rotated_scan.source != rotated_manifest.baseline() {
                    return Err(RecoveryError::RecoveryRequired);
                }
                manifest = rotated_manifest;
                active = rotation.new_generation;
                generation = active;
                path = rotation.new_path;
                file = rotated_file;
                scan = rotated_scan;
                Some(guard)
            }
            None => None,
        };
        let replay = journal::replay_wal_file_filtered(&file, &scan, table, choice.skip_through)
            .map_err(|error| journal::recovery_error(&path, error))?;
        let replayed = replay.revision.is_some();
        let revision = replay.revision.unwrap_or(choice.skip_through);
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
            RecoveryEvidence {
                undo_edits: replay.undo_edits,
                forward_edits: replay.forward_edits,
                undo_unavailable_reason: replay.undo_unavailable_reason,
                undo_depth_replayed: replay.undo_depth_replayed,
            },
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

pub(super) fn verify_manifest_baseline(
    target: &Path,
    manifest: &RecoveryManifest,
) -> RecoveryResult<()> {
    verified_manifest_baseline(target, manifest).map(|_| ())
}

/// Proves the candidate table matches the retained baseline handle, rebuilding if stale.
fn verify_or_rebuild_baseline(
    table: &mut PieceTable,
    baseline: Option<&VerifiedBaseline>,
) -> RecoveryResult<()> {
    let Some(baseline) = baseline else {
        if !table.is_empty() {
            *table = PieceTable::new();
        }
        return Ok(());
    };
    let file = baseline
        .file
        .as_ref()
        .ok_or(RecoveryError::RecoveryRequired)?;
    let identity =
        crate::buffer::mmap_win32::fingerprint_open_file(file).map_err(RecoveryError::Io)?;
    let encoded = crate::buffer::persistence::save::file_hash_open(file)
        .ok_or(RecoveryError::RecoveryRequired)?;
    let digest = ContentDigest::new(encoded.hash, encoded.length);
    if identity != baseline.identity || digest != baseline.digest {
        return Err(RecoveryError::RecoveryRequired);
    }
    let reference =
        super::super::encoding::table_from_verified_handle(file).map_err(RecoveryError::Io)?;
    let identity_after =
        crate::buffer::mmap_win32::fingerprint_open_file(file).map_err(RecoveryError::Io)?;
    let encoded_after = crate::buffer::persistence::save::file_hash_open(file)
        .ok_or(RecoveryError::RecoveryRequired)?;
    let digest_after = ContentDigest::new(encoded_after.hash, encoded_after.length);
    if identity_after != baseline.identity || digest_after != baseline.digest {
        return Err(RecoveryError::RecoveryRequired);
    }
    let expected = reference.content_digest().map_err(RecoveryError::Io)?;
    let actual = table.content_digest().map_err(RecoveryError::Io)?;
    if actual != expected {
        *table = reference;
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
        undo_depth_replayed: 0,
        undo_edits: Vec::new(),
        forward_edits: Vec::new(),
        undo_unavailable_reason: Some("no recovered delta"),
    }
}

fn report_with_baseline(
    status: RecoveryStatus,
    manifest: RecoveryManifest,
    revision: DocumentRevision,
    saved_revision: DocumentRevision,
    saved_history_state: HistoryStateId,
    replayed: bool,
    evidence: RecoveryEvidence,
) -> RecoveryReport {
    let RecoveryEvidence {
        undo_edits,
        forward_edits,
        undo_unavailable_reason,
        undo_depth_replayed,
    } = evidence;
    RecoveryReport {
        status,
        manifest,
        revision,
        saved_revision,
        saved_history_state,
        replayed,
        undo_depth_replayed,
        undo_edits,
        forward_edits,
        undo_unavailable_reason,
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
