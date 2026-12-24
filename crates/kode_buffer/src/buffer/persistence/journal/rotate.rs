// @author kongweiguang
#![deny(unsafe_code)]

//! Crash-safe copying of post-save transactions into a new WAL generation.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::DocumentRevision;
use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::persistence::save::OwnedTempFile;

use super::frame::{
    KIND_CHECKPOINT, KIND_TX_SHARD, MAX_FRAME_PAYLOAD_USIZE, encode_header, write_payload_shards,
};
use super::invalid_data;
use super::replay::walk_committed_groups;
use super::scan::{ScanOutcome, scan_file_any};
use super::status::JournalStatus;

/// Result of a completely written and synced generation copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RotationReceipt {
    /// New generation path, not yet referenced by a manifest.
    pub(crate) path: PathBuf,
    /// Number of logical document groups copied into the new generation.
    pub(crate) copied_groups: u64,
}

/// Copies only transactions newer than the published revision into a create-new file.
pub(crate) fn rotate_generation(
    old_journal: &Path,
    new_journal: &Path,
    new_source: Option<FileFingerprint>,
    saved_rev: DocumentRevision,
) -> io::Result<RotationReceipt> {
    if old_journal == new_journal {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "generation rotation requires distinct paths",
        ));
    }
    if let Some(parent) = new_journal.parent() {
        fs::create_dir_all(parent)?;
    }
    let old = match File::open(old_journal) {
        Ok(file) => Some(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let report = match old.as_ref() {
        Some(file) => Some(scan_file_any(file)?),
        None => None,
    };
    if let Some(report) = report.as_ref()
        && let ScanOutcome::InteriorCorruption {
            valid_prefix_end,
            corrupt_offset,
        } = report.outcome
    {
        return Err(JournalStatus::InteriorCorruption {
            valid_prefix_end,
            corrupt_offset,
        }
        .into_io());
    }
    let mut output = OwnedTempFile::create_at(new_journal)?;
    output.file_mut().write_all(&encode_header(new_source))?;
    let mut next_sequence = 1_u64;
    let mut next_group = 1_u64;
    let mut copied_groups = 0_u64;
    if let (Some(file), Some(report)) = (old.as_ref(), report.as_ref()) {
        walk_committed_groups(file, report, &mut |group| {
            if (group.kind != KIND_CHECKPOINT && group.kind != KIND_TX_SHARD)
                || group.doc_rev <= saved_rev.raw()
            {
                return Ok(());
            }
            write_payload_shards(
                output.file_mut(),
                group.kind,
                group.doc_rev,
                next_group,
                next_sequence,
                &group.payload,
            )?;
            let shards = if group.payload.is_empty() {
                1
            } else {
                group.payload.len().div_ceil(MAX_FRAME_PAYLOAD_USIZE)
            };
            let shard_count = u64::try_from(shards)
                .map_err(|_| invalid_data("generation shard count exceeds u64"))?;
            next_sequence = next_sequence
                .checked_add(shard_count)
                .ok_or_else(|| invalid_data("generation sequence exhausted"))?;
            next_group = next_group
                .checked_add(1)
                .ok_or_else(|| invalid_data("generation group identifier exhausted"))?;
            copied_groups = copied_groups
                .checked_add(1)
                .ok_or_else(|| invalid_data("generation group count exhausted"))?;
            Ok(())
        })?;
    }
    output.file().sync_all()?;
    crate::buffer::mmap_win32::sync_parent_dir(new_journal)?;
    output.disarm();
    Ok(RotationReceipt {
        path: new_journal.to_path_buf(),
        copied_groups,
    })
}
