// @author kongweiguang
#![deny(unsafe_code)]

//! Exact fallback lineage validation and atomic active-generation repair.

use std::fs::File;

use crate::buffer::persistence::manifest::{ContentDigest, RecoveryManifest, WalGeneration};
use crate::buffer::persistence::{journal, save};

use super::recovery::{GenerationScan, verify_manifest_baseline};
use super::{RecoveryError, RecoveryResult, RecoveryStream};

/// Checks the manifest-recorded generation for fallback use.
pub(super) fn fallback_lineage_matches(
    manifest: &RecoveryManifest,
    generation: WalGeneration,
) -> bool {
    if let Some(intent) = manifest.pending_save() {
        return generation == intent.old_generation();
    }
    if let Some(intent) = manifest.previous_save() {
        return generation == intent.old_generation();
    }
    true
}

/// Validates exact generation and baseline lineage; a digest alone is never sufficient.
pub(super) fn fallback_source_matches(
    manifest: &RecoveryManifest,
    generation: WalGeneration,
    report: &journal::ScanReport,
) -> bool {
    if let Some(intent) = manifest.pending_save() {
        return generation == intent.old_generation() && report.source == intent.old_baseline();
    }
    if let Some(intent) = manifest.previous_save() {
        return generation == intent.old_generation() && report.source == intent.old_baseline();
    }
    report.source == manifest.baseline()
}

/// Rebuilds and publishes a clean active generation before replay or cleanup continues.
pub(super) fn repair_fallback(
    stream: &RecoveryStream,
    manifest: &RecoveryManifest,
    fallback: GenerationScan,
) -> RecoveryResult<(RecoveryManifest, GenerationScan)> {
    if manifest.pending_save().is_some() {
        return Err(RecoveryError::RecoveryRequired);
    }
    verify_manifest_baseline(stream.target(), manifest)?;
    let mut generation = manifest.active_generation().next().ok_or_else(|| {
        RecoveryError::InvalidState("recovery generation counter exhausted".to_string())
    })?;
    let mut path = stream.paths().journal_path(generation);
    while path.exists() {
        generation = generation.next().ok_or_else(|| {
            RecoveryError::InvalidState("recovery generation counter exhausted".to_string())
        })?;
        path = stream.paths().journal_path(generation);
    }
    journal::rotate_generation(
        &fallback.path,
        &path,
        manifest.baseline(),
        manifest.saved_rev(),
    )
    .map_err(|error| journal::recovery_error(&path, error))?;
    let encoded = save::file_hash(stream.target()).ok_or(RecoveryError::RecoveryRequired)?;
    let rebuilt = manifest.clone().with_rebuilt_generation(
        generation,
        manifest.active_generation(),
        ContentDigest::new(encoded.hash, encoded.length),
    );
    let rebuilt = stream.publish_manifest(rebuilt)?;
    let file = File::open(&path)?;
    let report =
        journal::scan_file_any(&file).map_err(|error| journal::recovery_error(&path, error))?;
    Ok((
        rebuilt,
        GenerationScan {
            generation,
            path,
            file,
            report,
        },
    ))
}
