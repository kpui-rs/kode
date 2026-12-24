// @author kongweiguang
#![deny(unsafe_code)]

//! Test-only compatibility wrappers for the original document/ID journal API.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::{DocumentId, DocumentRevision, Edit};

use super::scan::ScanOutcome;
use super::status::JournalStatus;
use super::{
    AppendBasis, AppendHooks, COMPACTION_THRESHOLD_BYTES, append_wal_file_with_base, checkpoint,
    journal_path, replay, scan,
};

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
pub(crate) fn append_wal_with(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
    hooks: AppendHooks<'_>,
) -> io::Result<PathBuf> {
    let journal = journal_path(path, id)?;
    append_wal_file_with(journal, source, revision, edits, current, hooks)
}

/// Append implementation for an exact journal path and explicit test hooks.
pub(crate) fn append_wal_file_with(
    journal: PathBuf,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
    hooks: AppendHooks<'_>,
) -> io::Result<PathBuf> {
    append_wal_file_with_base(
        journal,
        source,
        AppendBasis {
            base_revision: None,
            strict_checkpoint: false,
        },
        revision,
        edits,
        current,
        hooks,
    )
}

/// Replays every complete, checksummed transaction onto the captured source table.
pub(crate) fn load_wal(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    table: &mut PieceTable,
) -> io::Result<Option<DocumentRevision>> {
    let journal = journal_path(path, id)?;
    load_wal_file(&journal, source, table)
}

/// Replays an exact generation file against its captured source fingerprint.
pub(crate) fn load_wal_file(
    journal: &Path,
    source: Option<FileFingerprint>,
    table: &mut PieceTable,
) -> io::Result<Option<DocumentRevision>> {
    let file = match fs::File::open(journal) {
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
    if report.last_discard_intent.is_some() {
        return Ok(None);
    }
    replay::replay_committed(&file, &report, table)
}
