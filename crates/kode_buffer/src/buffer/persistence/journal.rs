// @author kongweiguang
#![deny(unsafe_code)]

//! KODEJ03 transactional write-ahead log with crash-safe streaming recovery.

mod checkpoint;
mod crc32c;
mod delta;
mod frame;
mod replay;
mod resync;
mod scan;
mod status;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::DocumentId;
use crate::DocumentRevision;
use crate::Edit;
use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;

pub(crate) use self::scan::ScanOutcome;
pub(crate) use self::status::JournalStatus;

const MAX_QUEUED_EDIT_BYTES: usize = 4 * 1024 * 1024;
const COMPACTION_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;

/// Compaction and publication seams used by deterministic append tests.
pub(super) struct AppendHooks<'a> {
    pub(super) compaction_threshold_bytes: u64,
    pub(super) replace: checkpoint::ReplaceFn<'a>,
}

struct AppendContext<'a> {
    journal: &'a Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    current: &'a PieceTable,
    hooks: AppendHooks<'a>,
}

struct PreparedAppend {
    offset: u64,
    next_seq: u64,
    next_group: u64,
    truncate: bool,
}

/// Appends one revisioned edit transaction and compacts a large journal to a checkpoint.
pub(crate) fn append_wal(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
) -> io::Result<PathBuf> {
    append_wal_with(
        path,
        id,
        source,
        revision,
        edits,
        current,
        AppendHooks {
            compaction_threshold_bytes: COMPACTION_THRESHOLD_BYTES,
            replace: &checkpoint::replace_journal,
        },
    )
}

/// Append implementation with explicit compaction and replacement seams for tests.
pub(super) fn append_wal_with(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
    hooks: AppendHooks<'_>,
) -> io::Result<PathBuf> {
    let queued_bytes = edits.iter().try_fold(0_usize, |total, edit| {
        total
            .checked_add(20)
            .and_then(|bytes| bytes.checked_add(edit.replacement().len()))
    });
    let queued_bytes = queued_bytes.ok_or_else(|| invalid_data("journal queue size overflow"))?;
    if queued_bytes > MAX_QUEUED_EDIT_BYTES {
        return Err(invalid_data(
            "edit transaction exceeds the recovery queue cap",
        ));
    }
    if revision.raw() == 0 {
        return Err(JournalStatus::RevisionMismatch {
            expected: 1,
            actual: 0,
        }
        .into_io());
    }
    let payload = delta::encode_delta_payload(edits).map_err(JournalStatus::into_io)?;
    let journal = journal_path(path, id)?;
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    let context = AppendContext {
        journal: &journal,
        source,
        revision,
        current,
        hooks,
    };
    if path_exists(&journal)? {
        let mut file = OpenOptions::new().read(true).write(true).open(&journal)?;
        let prepared = prepare_append(&file, &context)?;
        let length = write_prepared(&mut file, &context, &prepared, &payload)?;
        drop(file);
        maybe_compact(&context, length);
        return Ok(journal);
    }
    let length = create_journal(&context, &payload)?;
    maybe_compact(&context, length);
    Ok(journal)
}

fn prepare_append(file: &fs::File, context: &AppendContext<'_>) -> io::Result<PreparedAppend> {
    let report = scan::scan_file(file, context.source)?;
    let (offset, truncate) = match report.outcome {
        ScanOutcome::Clean => (report.physical_valid_end, false),
        ScanOutcome::TruncatedTail {
            committed_group_end,
            ..
        } => (committed_group_end, true),
        ScanOutcome::InteriorCorruption {
            valid_prefix_end,
            corrupt_offset,
        } => {
            return Err(JournalStatus::InteriorCorruption {
                valid_prefix_end,
                corrupt_offset,
            }
            .into_io());
        }
    };
    if report.doc_group_count != 0 {
        let expected = report.committed_doc_rev.checked_add(1).ok_or_else(|| {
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
    let next_seq = report
        .committed_sequence
        .checked_add(1)
        .ok_or_else(|| JournalStatus::InvalidRecord("journal sequence exhausted").into_io())?;
    let next_group = report.max_tx_group_id.checked_add(1).ok_or_else(|| {
        JournalStatus::InvalidRecord("journal group identifier exhausted").into_io()
    })?;
    Ok(PreparedAppend {
        offset,
        next_seq,
        next_group,
        truncate,
    })
}

fn write_prepared(
    file: &mut fs::File,
    context: &AppendContext<'_>,
    prepared: &PreparedAppend,
    payload: &[u8],
) -> io::Result<u64> {
    if prepared.truncate {
        file.set_len(prepared.offset)?;
        file.sync_all()?;
    }
    file.seek(SeekFrom::Start(prepared.offset))?;
    frame::write_payload_shards(
        file,
        frame::KIND_TX_SHARD,
        context.revision.raw(),
        prepared.next_group,
        prepared.next_seq,
        payload,
    )?;
    file.sync_all()?;
    Ok(file.metadata()?.len())
}

fn create_journal(context: &AppendContext<'_>, payload: &[u8]) -> io::Result<u64> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(context.journal)?;
    file.write_all(&frame::encode_header(context.source))?;
    frame::write_payload_shards(
        &mut file,
        frame::KIND_TX_SHARD,
        context.revision.raw(),
        1,
        1,
        payload,
    )?;
    file.sync_all()?;
    Ok(file.metadata()?.len())
}

fn maybe_compact(context: &AppendContext<'_>, length: u64) {
    if length > context.hooks.compaction_threshold_bytes {
        let _ = checkpoint::write_checkpoint_table(
            context.journal,
            context.source,
            context.revision,
            context.current,
            context.hooks.replace,
        );
    }
}

/// Replaces recovery history with one verified snapshot after a save rebase.
pub(crate) fn rewrite_checkpoint_for_save(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    text: &str,
) -> io::Result<PathBuf> {
    rewrite_checkpoint_for_save_with(
        path,
        id,
        source,
        revision,
        text,
        &checkpoint::replace_journal,
    )
}

/// Checkpoint replacement with an explicit publication seam for fault injection.
pub(super) fn rewrite_checkpoint_for_save_with(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    text: &str,
    replace: checkpoint::ReplaceFn<'_>,
) -> io::Result<PathBuf> {
    let journal = journal_path(path, id)?;
    checkpoint::write_checkpoint_text(&journal, source, revision, text, replace)?;
    Ok(journal)
}

/// Replays every complete, checksummed transaction onto the captured source table.
pub(crate) fn load_wal(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    table: &mut PieceTable,
) -> io::Result<Option<DocumentRevision>> {
    let journal = journal_path(path, id)?;
    let file = match fs::File::open(&journal) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let report = scan::scan_file(&file, source)?;
    if let ScanOutcome::InteriorCorruption {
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
    replay::replay_committed(&file, &report, table)
}

/// Returns the journal path associated with a document and recovery ID.
pub(crate) fn journal_path(path: &Path, id: DocumentId) -> io::Result<PathBuf> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "document has no parent directory",
        )
    })?;
    Ok(parent
        .join(".kode-recovery")
        .join(format!("{}.journal", id.raw())))
}

/// Clears a journal only after replacement and remapping have both succeeded.
pub(crate) fn clear_wal(path: &Path, id: DocumentId) -> io::Result<()> {
    let journal = journal_path(path, id)?;
    ensure_compatible_journal(&journal)?;
    match fs::remove_file(journal) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Refuses to replace or delete a journal whose header is legacy, future, or corrupt.
pub(super) fn ensure_compatible_journal(path: &Path) -> io::Result<()> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let file_len = file.metadata()?.len();
    let header_len = usize::try_from(file_len.min(frame::HEADER_BYTES as u64))
        .map_err(|_| io::Error::other("journal header exceeds address space"))?;
    let mut header_bytes = vec![0_u8; header_len];
    if !header_bytes.is_empty() {
        frame::read_exact_at(&file, 0, &mut header_bytes)?;
    }
    frame::decode_header(&header_bytes).map_err(JournalStatus::into_io)?;
    Ok(())
}

/// Converts an internal buffer failure into an invalid journal operation error.
pub(super) fn buffer_to_io(error: crate::BufferError) -> io::Error {
    io::Error::other(error.to_string())
}

/// Creates a consistent invalid-data error for malformed journal bytes.
pub(super) fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn path_exists(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
