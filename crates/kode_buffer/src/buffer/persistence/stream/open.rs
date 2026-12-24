// @author kongweiguang
#![deny(unsafe_code)]

//! Stream-opening identity, legacy detection, and clean-reload helpers.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{DocumentId, DocumentRevision, HistoryStateId};

use super::super::journal;
use super::super::manifest::{RecoveryManifest, RecoveryPaths};
use super::super::recovery_id::RecoveryId;
use super::{RecoveryError, RecoveryResult};

pub(crate) fn fresh_after_discard(
    previous: &RecoveryManifest,
    baseline: Option<FileFingerprint>,
    savepoint: Option<(DocumentRevision, HistoryStateId)>,
) -> RecoveryResult<RecoveryManifest> {
    let (saved_rev, history) = savepoint.ok_or_else(|| {
        RecoveryError::InvalidState("a fresh stream requires a savepoint".to_string())
    })?;
    let generation = previous.active_generation().next().ok_or_else(|| {
        RecoveryError::InvalidState("recovery generation counter exhausted".to_string())
    })?;
    Ok(RecoveryManifest::at_savepoint(
        RecoveryId::generate()?,
        baseline,
        generation,
        saved_rev,
        history,
    ))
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
