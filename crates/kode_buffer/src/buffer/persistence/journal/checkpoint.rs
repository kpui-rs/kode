// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming checkpoint publication through an owned, identity-checked sibling file.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::ByteOffset;
use crate::DocumentRevision;
use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::persistence::save::{OwnedTempFile, target_identity};
use crate::buffer::piece_table::PieceTable;

use super::frame::{
    KIND_CHECKPOINT, MAX_FRAME_PAYLOAD_BYTES, RecordHeader, TX_END, TX_START, encode_header,
    write_record,
};
use super::{CheckpointDegradedError, CheckpointPhase, buffer_to_io, invalid_data};

const CHECKPOINT_CHUNK_BYTES: u64 = 256 * 1024;
const CHECKPOINT_GROUP_ID: u64 = 1;

/// Fault controls for checkpoint publication verification.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CheckpointOptions {
    pub(crate) fail_dir_sync: bool,
}

/// Replacement seam used by production and deterministic fault-injection tests.
pub(crate) type ReplaceFn<'a> =
    &'a dyn Fn(&Path, &Path, Option<FileFingerprint>) -> io::Result<Option<PathBuf>>;

/// Replaces an existing journal or publishes a new one without overwriting a racer.
pub(super) fn replace_journal(
    target: &Path,
    replacement: &Path,
    expected_target_identity: Option<FileFingerprint>,
) -> io::Result<Option<PathBuf>> {
    if target.exists() {
        crate::buffer::mmap_win32::replace_file(target, replacement, expected_target_identity)
    } else {
        crate::buffer::mmap_win32::move_new_file(target, replacement, expected_target_identity)
            .map(|()| None)
    }
}

/// Streams a string snapshot into a new checkpoint journal.
#[cfg(test)]
pub(super) fn write_checkpoint_text(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    text: &str,
    replace: ReplaceFn<'_>,
) -> io::Result<()> {
    write_checkpoint(
        journal,
        source,
        revision,
        ChunkSource::Text(text),
        replace,
        CheckpointOptions::default(),
    )
}

/// Streams bounded `PieceTable` ranges into a new checkpoint journal.
pub(super) fn write_checkpoint_table(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    table: &PieceTable,
    replace: ReplaceFn<'_>,
) -> io::Result<()> {
    write_checkpoint_table_with_options(
        journal,
        source,
        revision,
        table,
        replace,
        CheckpointOptions::default(),
    )
}

/// Streams a table checkpoint with explicit publication fault controls.
pub(crate) fn write_checkpoint_table_with_options(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    table: &PieceTable,
    replace: ReplaceFn<'_>,
    options: CheckpointOptions,
) -> io::Result<()> {
    write_checkpoint(
        journal,
        source,
        revision,
        ChunkSource::Table(table),
        replace,
        options,
    )
}

#[derive(Clone, Copy, Debug)]
enum ChunkSource<'a> {
    #[cfg(test)]
    Text(&'a str),
    Table(&'a PieceTable),
}

impl ChunkSource<'_> {
    fn len(self) -> u64 {
        match self {
            #[cfg(test)]
            Self::Text(text) => text.len() as u64,
            Self::Table(table) => table.len(),
        }
    }

    fn chunk(self, start: u64) -> io::Result<(Vec<u8>, bool)> {
        let total = self.len();
        if start > total {
            return Err(invalid_data("checkpoint offset exceeds the document"));
        }
        let mut end = start.saturating_add(CHECKPOINT_CHUNK_BYTES).min(total);
        match self {
            #[cfg(test)]
            Self::Text(text) => {
                while end > start {
                    let index = usize::try_from(end)
                        .map_err(|_| invalid_data("checkpoint offset exceeds address space"))?;
                    if text.is_char_boundary(index) {
                        break;
                    }
                    end -= 1;
                }
                if end == start && start < total {
                    return Err(invalid_data("checkpoint split is not a UTF-8 boundary"));
                }
                let start_index = usize::try_from(start)
                    .map_err(|_| invalid_data("checkpoint offset exceeds address space"))?;
                let end_index = usize::try_from(end)
                    .map_err(|_| invalid_data("checkpoint offset exceeds address space"))?;
                Ok((
                    text.as_bytes()[start_index..end_index].to_vec(),
                    end == total,
                ))
            }
            Self::Table(table) => {
                while end > start && !table.is_boundary(ByteOffset(end)).map_err(buffer_to_io)? {
                    end -= 1;
                }
                if end == start && start < total {
                    return Err(invalid_data("checkpoint split is not a UTF-8 boundary"));
                }
                let bytes = table
                    .read_range(ByteOffset(start), ByteOffset(end))
                    .map_err(buffer_to_io)?;
                if std::str::from_utf8(&bytes).is_err() {
                    return Err(invalid_data("checkpoint chunk is not UTF-8"));
                }
                Ok((bytes, end == total))
            }
        }
    }
}

fn write_checkpoint(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    chunks: ChunkSource<'_>,
    replace: ReplaceFn<'_>,
    options: CheckpointOptions,
) -> io::Result<()> {
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    super::ensure_compatible_journal(journal)?;
    let expected_target_identity = target_identity(journal)?;
    let mut temporary = OwnedTempFile::create_sibling(journal)?;
    temporary.file_mut()?.write_all(&encode_header(source))?;
    write_checkpoint_group(temporary.file_mut()?, revision, chunks)?;
    let mut publication = temporary
        .publish_with(journal, expected_target_identity, replace)
        .map_err(|_error| {
            io::Error::other(CheckpointDegradedError::new(CheckpointPhase::BeforeReplace))
        })?;
    if options.fail_dir_sync {
        return Err(io::Error::other(CheckpointDegradedError::new(
            CheckpointPhase::AfterReplaceBeforeDirSync,
        )));
    }
    crate::buffer::mmap_win32::sync_parent_dir(journal).map_err(|_error| {
        io::Error::other(CheckpointDegradedError::new(
            CheckpointPhase::AfterReplaceBeforeDirSync,
        ))
    })?;
    publication.commit().map_err(|_error| {
        io::Error::other(CheckpointDegradedError::new(CheckpointPhase::BackupCleanup))
    })
}

fn write_checkpoint_group<W: Write>(
    writer: &mut W,
    revision: DocumentRevision,
    chunks: ChunkSource<'_>,
) -> io::Result<()> {
    let mut offset = 0_u64;
    let mut shard_index = 0_u32;
    let mut journal_seq = 1_u64;
    loop {
        let (payload, last) = chunks.chunk(offset)?;
        let payload_len = u64::try_from(payload.len())
            .map_err(|_| invalid_data("checkpoint chunk exceeds u64"))?;
        if payload_len > MAX_FRAME_PAYLOAD_BYTES {
            return Err(invalid_data("checkpoint chunk exceeds the frame ceiling"));
        }
        let mut tx_flags = 0_u8;
        if shard_index == 0 {
            tx_flags |= TX_START;
        }
        if last {
            tx_flags |= TX_END;
        }
        let header = RecordHeader {
            record_kind: KIND_CHECKPOINT,
            tx_flags,
            journal_seq,
            doc_rev: revision.raw(),
            tx_group_id: CHECKPOINT_GROUP_ID,
            shard_index,
            payload_len,
        };
        write_record(writer, &header, &payload)?;
        if last {
            return Ok(());
        }
        if payload.is_empty() {
            return Err(invalid_data("checkpoint chunk made no progress"));
        }
        offset = offset
            .checked_add(payload_len)
            .ok_or_else(|| invalid_data("checkpoint offset overflow"))?;
        shard_index = shard_index
            .checked_add(1)
            .ok_or_else(|| invalid_data("checkpoint shard index overflow"))?;
        journal_seq = journal_seq
            .checked_add(1)
            .ok_or_else(|| invalid_data("checkpoint sequence overflow"))?;
    }
}
