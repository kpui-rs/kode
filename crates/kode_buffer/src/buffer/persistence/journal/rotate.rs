// @author kongweiguang
#![deny(unsafe_code)]

//! Crash-safe, frame-streaming copy of post-save transactions into a new WAL generation.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

use crate::DocumentRevision;
use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::persistence::save::OwnedTempFile;

use super::frame::{
    HEADER_BYTES, KIND_CHECKPOINT, KIND_TX_SHARD, encode_header, write_payload_shards_from_reader,
};
use super::invalid_data;
use super::replay::GroupReader;
use super::scan_file_any;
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
    old_journal: &std::path::Path,
    new_journal: &std::path::Path,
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
    if report
        .as_ref()
        .is_some_and(|report| report.last_discard_intent.is_some())
    {
        return Err(JournalStatus::DiscardedGeneration.into_io());
    }
    let mut output = OwnedTempFile::create_sibling(new_journal)?;
    output.file_mut()?.write_all(&encode_header(new_source))?;
    let mut position = HEADER_BYTES as u64;
    let mut expected_sequence = 1_u64;
    let mut next_sequence = 1_u64;
    let mut next_group = 1_u64;
    let mut copied_groups = 0_u64;
    if let (Some(file), Some(report)) = (old.as_ref(), report.as_ref()) {
        while position < report.committed_group_end {
            let mut reader = GroupReader::new(
                file,
                report.committed_group_end,
                position,
                expected_sequence,
            )?;
            let kind = reader.kind();
            let doc_rev = reader.doc_rev();
            if (kind == KIND_CHECKPOINT || kind == KIND_TX_SHARD) && doc_rev > saved_rev.raw() {
                let written = write_payload_shards_from_reader(
                    output.file_mut()?,
                    kind,
                    doc_rev,
                    next_group,
                    next_sequence,
                    &mut reader,
                )?;
                next_sequence = written
                    .last_sequence
                    .checked_add(1)
                    .ok_or_else(|| invalid_data("generation sequence exhausted"))?;
                next_group = next_group
                    .checked_add(1)
                    .ok_or_else(|| invalid_data("generation group identifier exhausted"))?;
                copied_groups = copied_groups
                    .checked_add(1)
                    .ok_or_else(|| invalid_data("generation group count exhausted"))?;
            }
            let receipt = reader.finish()?;
            position = receipt.end;
            expected_sequence = receipt.next_sequence;
        }
    }
    output.file()?.sync_all()?;
    let mut publication = output.publish_with(new_journal, None, |target, source, expected| {
        crate::buffer::mmap_win32::move_new_file(target, source, expected).map(|()| None)
    })?;
    crate::buffer::mmap_win32::sync_parent_dir(new_journal)?;
    publication.commit()?;
    Ok(RotationReceipt {
        path: new_journal.to_path_buf(),
        copied_groups,
    })
}
