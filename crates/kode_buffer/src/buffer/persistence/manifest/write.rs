// @author kongweiguang
#![deny(unsafe_code)]

//! Phase-aware manifest publication and authoritative error classification.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use crate::DocumentId;

use super::super::save::{OwnedTempFile, PublishMode, is_recovery_required, target_identity};
use super::RecoveryManifest;
use super::codec::encode_manifest;

/// The furthest manifest publication phase reached before an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ManifestWritePhase {
    /// No replacement was confirmed.
    BeforeReplace,
    /// Replacement occurred but directory durability is unconfirmed.
    AfterReplaceBeforeDirSync,
    /// Replacement is durable but backup retirement failed.
    BackupCleanup,
}

/// A manifest publication error with its exact phase and source.
#[derive(Debug)]
pub(crate) struct ManifestWriteError {
    pub(crate) phase: ManifestWritePhase,
    pub(crate) source: io::Error,
}

impl ManifestWriteError {
    fn new(phase: ManifestWritePhase, source: io::Error) -> Self {
        Self { phase, source }
    }
}

impl std::fmt::Display for ManifestWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "manifest publication failed during {:?}: {}",
            self.phase, self.source
        )
    }
}

impl std::error::Error for ManifestWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Deterministic post-publication fault controls.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ManifestWriteOptions {
    pub(crate) fail_dir_sync: bool,
    pub(crate) fail_backup_cleanup: bool,
}

/// Writes a manifest with default production fault controls.
pub(crate) fn write_manifest(
    path: &Path,
    manifest: &RecoveryManifest,
    id: DocumentId,
) -> Result<(), ManifestWriteError> {
    write_manifest_with_options(path, manifest, id, ManifestWriteOptions::default())
}

/// Writes and syncs a manifest through an identity-checked owned sibling file.
pub(crate) fn write_manifest_with_options(
    path: &Path,
    manifest: &RecoveryManifest,
    id: DocumentId,
    options: ManifestWriteOptions,
) -> Result<(), ManifestWriteError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| ManifestWriteError::new(ManifestWritePhase::BeforeReplace, error))?;
    }
    let bytes = encode_manifest(manifest)
        .map_err(|error| ManifestWriteError::new(ManifestWritePhase::BeforeReplace, error))?;
    let expected_target_identity = target_identity(path)
        .map_err(|error| ManifestWriteError::new(ManifestWritePhase::BeforeReplace, error))?;
    let mut temporary = OwnedTempFile::create(path, id)
        .map_err(io::Error::other)
        .map_err(|error| ManifestWriteError::new(ManifestWritePhase::BeforeReplace, error))?;
    temporary
        .file_mut()
        .and_then(|file| file.write_all(&bytes))
        .map_err(|error| ManifestWriteError::new(ManifestWritePhase::BeforeReplace, error))?;
    let mode = if path.exists() {
        PublishMode::Replace
    } else {
        PublishMode::CreateNew
    };
    let mut publication = temporary
        .publish(path, mode, expected_target_identity)
        .map_err(|error| {
            let phase = if is_recovery_required(&error) {
                ManifestWritePhase::AfterReplaceBeforeDirSync
            } else {
                ManifestWritePhase::BeforeReplace
            };
            ManifestWriteError::new(phase, error)
        })?;
    if options.fail_dir_sync {
        return Err(ManifestWriteError::new(
            ManifestWritePhase::AfterReplaceBeforeDirSync,
            io::Error::other("injected manifest directory sync failure"),
        ));
    }
    crate::buffer::mmap_win32::sync_parent_dir(path).map_err(|error| {
        ManifestWriteError::new(ManifestWritePhase::AfterReplaceBeforeDirSync, error)
    })?;
    if options.fail_backup_cleanup {
        return Err(ManifestWriteError::new(
            ManifestWritePhase::BackupCleanup,
            io::Error::other("injected manifest backup cleanup failure"),
        ));
    }
    publication
        .commit()
        .map_err(|error| ManifestWriteError::new(ManifestWritePhase::BackupCleanup, error))
}
