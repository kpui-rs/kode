// @author kongweiguang
#![deny(unsafe_code)]

//! The single production scan-result gate and typed recovery conversions.

use std::fs;
use std::io;
use std::path::Path;

use crate::buffer::mmap_paged::FileFingerprint;

use super::scan::{ScanOutcome, ScanReport};
use super::status::JournalStatus;
use super::{scan, status};

#[cfg(test)]
std::thread_local! {
    static PRODUCTION_SCANS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_production_scan() {
    PRODUCTION_SCANS.with(|count| count.set(count.get().saturating_add(1)));
}

#[cfg(not(test))]
fn note_production_scan() {}

#[cfg(test)]
pub(crate) fn production_scan_count() -> u64 {
    PRODUCTION_SCANS.with(std::cell::Cell::get)
}

/// Applies the single production scan-result gate before any mutation or replay.
fn gate_scan(report: ScanReport) -> io::Result<ScanReport> {
    match report.outcome {
        ScanOutcome::InteriorCorruption {
            valid_prefix_end,
            corrupt_offset,
        } => Err(JournalStatus::ManualRecoveryRequired {
            valid_prefix_end,
            corrupt_offset,
        }
        .into_io()),
        ScanOutcome::Clean | ScanOutcome::TruncatedTail { .. } => Ok(report),
    }
}

/// Scans any source baseline through the production gate.
pub(crate) fn scan_file_any(file: &fs::File) -> io::Result<ScanReport> {
    note_production_scan();
    gate_scan(scan::scan_file_any(file)?)
}

/// Returns whether a generation contains a durable discard tombstone.
pub(crate) fn generation_has_discard(path: &Path) -> io::Result<bool> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    Ok(scan_file_any(&file)?.last_discard_intent.is_some())
}

/// Scans an expected source baseline through the production gate.
pub(crate) fn scan_file(
    file: &fs::File,
    expected: Option<FileFingerprint>,
) -> io::Result<ScanReport> {
    note_production_scan();
    gate_scan(scan::scan_file(file, expected)?)
}

/// Returns whether the active file ended during its initial fixed header.
pub(crate) fn is_incomplete_header(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|source| source.downcast_ref::<status::StatusError>())
        .is_some_and(|status| status.0 == JournalStatus::IncompleteHeader)
}

/// Preserves the typed manual-recovery decision and its intact artifact path.
pub(crate) fn recovery_error(path: &Path, error: io::Error) -> super::super::stream::RecoveryError {
    if error
        .get_ref()
        .and_then(|source| source.downcast_ref::<status::StatusError>())
        .is_some_and(|status| status.0 == JournalStatus::DiscardedGeneration)
    {
        return super::super::stream::RecoveryError::Discarded;
    }
    if let Some(phase) = super::checkpoint_phase(&error) {
        return super::super::stream::RecoveryError::CheckpointDegraded(phase);
    }
    if error
        .get_ref()
        .and_then(|source| source.downcast_ref::<status::StatusError>())
        .is_some_and(|status| status.0 == JournalStatus::DurabilityUncertain)
    {
        return super::super::stream::RecoveryError::DurabilityUncertain;
    }
    if let Some(status) = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<status::StatusError>())
        && let JournalStatus::ManualRecoveryRequired {
            valid_prefix_end,
            corrupt_offset,
        } = status.0
    {
        return super::super::stream::RecoveryError::ManualRecoveryRequired {
            artifact: path.to_path_buf(),
            valid_prefix_end,
            corrupt_offset,
        };
    }
    super::super::stream::RecoveryError::Io(error)
}
