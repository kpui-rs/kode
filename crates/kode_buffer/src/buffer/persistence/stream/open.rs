// @author kongweiguang
#![deny(unsafe_code)]

//! Stream-opening identity, legacy detection, and clean-reload helpers.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{DocumentId, DocumentRevision, HistoryStateId};

use super::super::journal;
use super::super::manifest::{
    RecoveryManifest, RecoveryPaths, default_recovery_root, read_manifest,
};
use super::super::recovery_id::RecoveryId;
use super::super::save;
use super::super::stream_lock::StreamLock;
use super::{RecoveryError, RecoveryResult, RecoveryStream};

/// One validated recovery lineage and its current lock state.
#[derive(Clone, Debug)]
pub struct RecoveryCandidate {
    manifest: RecoveryManifest,
    locked: bool,
}

impl RecoveryCandidate {
    /// Returns the validated manifest for this candidate.
    #[must_use]
    pub const fn manifest(&self) -> &RecoveryManifest {
        &self.manifest
    }

    /// Returns the candidate's stable stream identity.
    #[must_use]
    pub const fn recovery_id(&self) -> RecoveryId {
        self.manifest.recovery_id()
    }

    /// Returns whether another live stream currently owns the candidate lock.
    #[must_use]
    pub const fn is_locked(&self) -> bool {
        self.locked
    }
}

/// Savepoint metadata and optional predecessor link for opening a fresh lazy stream.
pub(super) struct SavepointOpen {
    pub(super) saved_rev: DocumentRevision,
    pub(super) saved_history_state: HistoryStateId,
    pub(super) baseline: Option<FileFingerprint>,
    pub(super) supersedes: Option<RecoveryId>,
}

impl RecoveryStream {
    /// Creates a fresh lazy stream bound to the fingerprint captured at document open.
    pub(crate) fn open_fresh_with_savepoint(
        target: &Path,
        id: DocumentId,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
        baseline: Option<FileFingerprint>,
    ) -> RecoveryResult<Self> {
        Self::open_fresh_superseding_with_savepoint(
            target,
            id,
            saved_rev,
            saved_history_state,
            baseline,
            None,
        )
    }

    /// Creates a fresh lazy stream whose initial manifest already declares `supersedes`.
    ///
    /// Rejects self-supersession and any cycle before writing the manifest. Because discovery
    /// ignores unestablished successors with no durable WAL records, `supersedes` becomes
    /// discovery-visible atomically with the successor's first CRC-valid checkpoint.
    pub(crate) fn open_fresh_superseding_with_savepoint(
        target: &Path,
        id: DocumentId,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
        baseline: Option<FileFingerprint>,
        supersedes: Option<RecoveryId>,
    ) -> RecoveryResult<Self> {
        let recovery_id = RecoveryId::generate_os()?;
        let paths = RecoveryPaths::for_stream(&default_recovery_root()?, target, id, recovery_id)?;
        Self::open_inner_with_savepoint(
            target,
            id,
            paths,
            recovery_id,
            Some(SavepointOpen {
                saved_rev,
                saved_history_state,
                baseline,
                supersedes,
            }),
        )
    }

    /// Returns every validated pending candidate without hiding ambiguous lineages.
    pub fn discover(target: &Path, id: DocumentId) -> RecoveryResult<Vec<RecoveryCandidate>> {
        Self::discover_with_root(&default_recovery_root()?, target, id)
    }

    /// Returns every validated pending candidate beneath an explicit root.
    pub fn discover_with_root(
        root: &Path,
        target: &Path,
        id: DocumentId,
    ) -> RecoveryResult<Vec<RecoveryCandidate>> {
        discover_recovery_candidates(root, target, id)
    }
}

/// Finds all compatible non-discarded lineages in the target-specific directory.
pub(crate) fn discover_recovery_candidates(
    root: &Path,
    target: &Path,
    id: DocumentId,
) -> RecoveryResult<Vec<RecoveryCandidate>> {
    let probe = RecoveryId::generate_os()?;
    let paths = RecoveryPaths::for_stream(root, target, id, probe)?;
    let entries = match fs::read_dir(paths.directory()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(RecoveryError::Io(error)),
    };
    let actual_identity = fingerprint_or_none(target)?;
    let actual_digest = save::file_hash(target);
    let mut supersedes_edges = BTreeMap::new();
    let mut superseded_ids = BTreeSet::new();
    let mut pending = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("manifest") {
            continue;
        }
        let manifest = read_manifest(&path)?.ok_or_else(|| {
            RecoveryError::InvalidState(
                "recovery manifest disappeared during discovery".to_string(),
            )
        })?;
        if !lineage_matches(&manifest, actual_identity, actual_digest) {
            continue;
        }
        if let Some(predecessor) = manifest.supersedes_recovery_id() {
            supersedes_edges.insert(manifest.recovery_id(), predecessor);
        }
        let manifest_paths = RecoveryPaths::for_stream(root, target, id, manifest.recovery_id())?;
        let active_journal = manifest_paths.journal_path(manifest.active_generation());
        let wal_has_discard = if manifest.discard().is_some() {
            false
        } else {
            match journal::generation_has_discard(&active_journal) {
                Ok(has_discard) => has_discard,
                Err(error) if journal::is_incomplete_header(&error) => false,
                Err(error) => return Err(journal::recovery_error(&active_journal, error)),
            }
        };
        let has_discard = manifest.discard().is_some() || wal_has_discard;
        let needs_recovery = if has_discard {
            false
        } else {
            manifest.pending_save().is_some() || journal::journal_needs_recovery(&active_journal)?
        };
        // A compatible successor suppresses its predecessor only once durably established via
        // either a discard barrier or recoverable state, preventing discarded lineages from
        // resurrecting older edits while ignoring unestablished empty manifests.
        if (has_discard || needs_recovery)
            && let Some(predecessor) = manifest.supersedes_recovery_id()
            && predecessor != manifest.recovery_id()
        {
            superseded_ids.insert(predecessor);
        }
        if !has_discard && needs_recovery {
            pending.push((path, manifest));
        }
    }
    if has_supersession_cycle(&supersedes_edges) {
        return Err(RecoveryError::InvalidState(
            "cyclic recovery lineage supersession detected".to_string(),
        ));
    }
    let mut candidates = Vec::new();
    for (path, manifest) in pending {
        if superseded_ids.contains(&manifest.recovery_id()) {
            continue;
        }
        let locked = match StreamLock::acquire(&path.with_extension("lock")) {
            Ok(lock) => {
                drop(lock);
                false
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => true,
            Err(error) => return Err(RecoveryError::Io(error)),
        };
        candidates.push(RecoveryCandidate { manifest, locked });
    }
    Ok(candidates)
}

/// Rejects self-supersession or any cycle created by adding `source -> predecessor`.
pub(super) fn reject_supersession_cycle(
    directory: &Path,
    target: &Path,
    source: RecoveryId,
    predecessor: RecoveryId,
) -> RecoveryResult<()> {
    if predecessor == source {
        return Err(RecoveryError::InvalidState(
            "recovery stream cannot supersede itself".to_string(),
        ));
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(RecoveryError::Io(error)),
    };
    let actual_identity = fingerprint_or_none(target)?;
    let actual_digest = save::file_hash(target);
    let mut edges = BTreeMap::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("manifest") {
            continue;
        }
        let Some(manifest) = read_manifest(&path)? else {
            continue;
        };
        if !lineage_matches(&manifest, actual_identity, actual_digest) {
            continue;
        }
        if let Some(existing_pred) = manifest.supersedes_recovery_id() {
            edges.insert(manifest.recovery_id(), existing_pred);
        }
    }
    edges.insert(source, predecessor);
    if has_supersession_cycle(&edges) {
        return Err(RecoveryError::InvalidState(
            "cyclic recovery lineage supersession rejected".to_string(),
        ));
    }
    Ok(())
}

/// Returns whether `edges` contains any directed cycle, including self-loops.
fn has_supersession_cycle(edges: &BTreeMap<RecoveryId, RecoveryId>) -> bool {
    let mut verified = BTreeSet::new();
    for &start in edges.keys() {
        if verified.contains(&start) {
            continue;
        }
        let mut path = BTreeSet::new();
        let mut current = start;
        loop {
            if verified.contains(&current) {
                break;
            }
            if !path.insert(current) {
                return true;
            }
            let Some(&next) = edges.get(&current) else {
                break;
            };
            current = next;
        }
        verified.extend(path);
    }
    false
}

/// Matches target identity first and published content digest second.
fn lineage_matches(
    manifest: &RecoveryManifest,
    identity: Option<FileFingerprint>,
    digest: Option<save::EncodedFile>,
) -> bool {
    if manifest.baseline() == identity {
        return true;
    }
    let digest_matches = |expected: crate::buffer::persistence::manifest::ContentDigest| {
        digest.is_some_and(|actual| {
            actual.hash == expected.hash() && actual.length == expected.length()
        })
    };
    manifest.saved_digest().is_some_and(digest_matches)
        || manifest.pending_save().is_some_and(|intent| {
            intent.expected_identity() == identity && identity.is_some()
                || digest_matches(intent.expected_digest())
        })
}

pub(crate) fn fingerprint_or_none(path: &Path) -> RecoveryResult<Option<FileFingerprint>> {
    match crate::buffer::mmap_win32::fingerprint(path) {
        Ok(fingerprint) => Ok(Some(fingerprint)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(RecoveryError::Io(error)),
    }
}

pub(crate) fn find_legacy_v2(
    target: &Path,
    id: DocumentId,
    paths: &RecoveryPaths,
) -> RecoveryResult<Option<PathBuf>> {
    let adjacent = journal::journal_path(target, id)?;
    for path in [adjacent, paths.legacy_journal_path()] {
        if has_magic(&path, b"KODEJ02\0")? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

pub(crate) fn find_legacy_v3(
    target: &Path,
    id: DocumentId,
    paths: &RecoveryPaths,
) -> RecoveryResult<Option<PathBuf>> {
    let adjacent = journal::journal_path(target, id)?;
    for path in [adjacent, paths.legacy_journal_path()] {
        if path.exists() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

pub(crate) fn has_magic(path: &Path, magic: &[u8; 8]) -> RecoveryResult<bool> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(RecoveryError::Io(error)),
    };
    let mut bytes = [0_u8; 8];
    let mut read = 0_usize;
    while read < bytes.len() {
        let count = file.read(&mut bytes[read..])?;
        if count == 0 {
            break;
        }
        read += count;
    }
    Ok(read == bytes.len() && &bytes == magic)
}
