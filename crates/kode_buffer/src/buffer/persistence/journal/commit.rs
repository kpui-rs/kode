// @author kongweiguang
#![deny(unsafe_code)]

//! WAL frame writes, post-commit error classification, and checkpoint selection.

use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};

use super::{
    AppendContext, CheckpointDegradedError, CheckpointPhase, JournalStatus, PreparedAppend, delta,
    frame,
};

/// Classifies a failure after the frame group or prior commit became durable.
pub(super) fn post_commit_error(error: io::Error) -> io::Error {
    if checkpoint_phase(&error).is_some()
        || error
            .get_ref()
            .and_then(|source| source.downcast_ref::<super::status::StatusError>())
            .is_some_and(|status| status.0 == JournalStatus::DurabilityUncertain)
    {
        error
    } else {
        JournalStatus::DurabilityUncertain.into_io()
    }
}

/// Writes one transaction into an existing generation after preserving its committed prefix.
pub(super) fn write_prepared(
    file: &mut fs::File,
    context: &AppendContext<'_>,
    prepared: &PreparedAppend,
) -> io::Result<(u64, frame::ShardReceipt)> {
    if prepared.truncate {
        file.set_len(prepared.offset)?;
        file.sync_all()?;
    }
    file.seek(SeekFrom::Start(prepared.offset))?;
    let mut payload = delta::DeltaPayloadReader::new(context.edits)?;
    let receipt = frame::write_payload_shards_from_reader(
        file,
        frame::KIND_TX_SHARD,
        context.revision.raw(),
        prepared.next_group,
        prepared.next_seq,
        &mut payload,
    )?;
    let result = (|| {
        if context.sync_failure == 1 {
            return Err(JournalStatus::DurabilityUncertain.into_io());
        }
        file.sync_all()
            .map_err(|_| JournalStatus::DurabilityUncertain.into_io())?;
        if context.sync_failure == 4 {
            return Err(JournalStatus::DurabilityUncertain.into_io());
        }
        Ok((file.metadata()?.len(), receipt))
    })();
    result.map_err(post_commit_error)
}

/// Creates a generation, writes one complete frame group, then crosses the commit boundary.
pub(super) fn create_journal(
    context: &AppendContext<'_>,
) -> io::Result<(u64, frame::ShardReceipt)> {
    if let Some(base) = context.base_revision {
        let expected = base.raw().checked_add(1).ok_or_else(|| {
            JournalStatus::RevisionMismatch {
                expected: u64::MAX,
                actual: context.revision.raw(),
            }
            .into_io()
        })?;
        if context.revision.raw() != expected {
            return Err(JournalStatus::RevisionMismatch {
                expected,
                actual: context.revision.raw(),
            }
            .into_io());
        }
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(context.journal)?;
    file.write_all(&frame::encode_header(context.source))?;
    let mut payload = delta::DeltaPayloadReader::new(context.edits)?;
    let receipt = frame::write_payload_shards_from_reader(
        &mut file,
        frame::KIND_TX_SHARD,
        context.revision.raw(),
        1,
        1,
        &mut payload,
    )?;
    let result = (|| {
        if context.sync_failure == 1 {
            return Err(JournalStatus::DurabilityUncertain.into_io());
        }
        file.sync_all()
            .map_err(|_| JournalStatus::DurabilityUncertain.into_io())?;
        if context.sync_failure == 2 || context.sync_failure == 4 {
            return Err(JournalStatus::DurabilityUncertain.into_io());
        }
        crate::buffer::mmap_win32::sync_parent_dir(context.journal)
            .map_err(|_| JournalStatus::DurabilityUncertain.into_io())?;
        Ok((file.metadata()?.len(), receipt))
    })();
    result.map_err(post_commit_error)
}

/// Compacts a completed append when it crosses the configured byte threshold.
pub(super) fn maybe_compact(context: &AppendContext<'_>, length: u64) -> io::Result<bool> {
    if length <= context.hooks.compaction_threshold_bytes {
        return Ok(false);
    }
    match super::checkpoint::write_checkpoint_table_with_options(
        context.journal,
        context.source,
        context.revision,
        context.current,
        context.hooks.replace,
        super::checkpoint::CheckpointOptions {
            fail_dir_sync: context.sync_failure == 3,
        },
    ) {
        Ok(()) => Ok(true),
        Err(error) => {
            let phase = checkpoint_phase(&error).unwrap_or(CheckpointPhase::BeforeReplace);
            if phase != CheckpointPhase::BeforeReplace || context.strict_checkpoint {
                Err(wrap_checkpoint_error(error))
            } else {
                Ok(false)
            }
        }
    }
}

/// Returns the typed checkpoint phase carried by an I/O error.
pub(crate) fn checkpoint_phase(error: &io::Error) -> Option<CheckpointPhase> {
    error
        .get_ref()
        .and_then(|source| source.downcast_ref::<CheckpointDegradedError>())
        .map(CheckpointDegradedError::phase)
}

/// Preserves a typed checkpoint error or classifies an untyped pre-replace failure.
fn wrap_checkpoint_error(error: io::Error) -> io::Error {
    if checkpoint_phase(&error).is_some() {
        error
    } else {
        io::Error::other(CheckpointDegradedError::new(CheckpointPhase::BeforeReplace))
    }
}
